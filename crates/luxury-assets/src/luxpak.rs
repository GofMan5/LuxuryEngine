//! 4 KiB page-aligned streaming `.luxpak` archive format (`LUXPAK01`) with pure-Rust LZ77 block
//! compression, SHA-256 entry integrity, TOC-only `open`, and strict compression-bomb guards.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use uuid::Uuid;

pub const LUXPAK_MAGIC: &[u8; 8] = b"LUXPAK01";
pub const LUXPAK_PAGE_SIZE: usize = 4096;
pub const MAX_DECOMPRESSED_ENTRY_BYTES: usize = 64 * 1024 * 1024;
const MAX_COMPRESSED_ENTRY_BYTES: u64 = (MAX_DECOMPRESSED_ENTRY_BYTES as u64) + 1024 * 1024;
const MAX_TOC_ENTRIES: usize = 65_536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LuxPakEntryKind {
    MeshLod = 0,
    TextureMip = 1,
    AudioWav = 2,
    SceneJson = 3,
    PrefabJson = 4,
    Raw = 5,
}

impl LuxPakEntryKind {
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::MeshLod),
            1 => Some(Self::TextureMip),
            2 => Some(Self::AudioWav),
            3 => Some(Self::SceneJson),
            4 => Some(Self::PrefabJson),
            5 => Some(Self::Raw),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LuxPakInput<'a> {
    pub id: Uuid,
    pub level: u8,
    pub kind: LuxPakEntryKind,
    pub data: &'a [u8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LuxPakTocEntry {
    pub id: Uuid,
    pub level: u8,
    pub kind: LuxPakEntryKind,
    pub offset: u64,
    pub compressed_len: u32,
    pub uncompressed_len: u32,
    pub sha256: [u8; 32],
}

fn sha256_of(bytes: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(bytes);
    let d = h.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&d);
    out
}

/// Fast pure-Rust LZ77 byte-token compressor:
/// token `0x00..=0x7F` = `lit_count = token + 1` literal bytes;
/// token `0x80..=0xFF` = `match_len = (token & 0x7F) + 3` followed by `u16` back-distance.
pub fn compress_lz_block(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0usize;
    let mut lit_start = 0usize;

    let flush_lits = |out: &mut Vec<u8>, slice: &[u8]| {
        let mut off = 0usize;
        while off < slice.len() {
            let chunk = (slice.len() - off).min(128);
            out.push((chunk - 1) as u8);
            out.extend_from_slice(&slice[off..off + chunk]);
            off += chunk;
        }
    };

    let mut head: HashMap<[u8; 3], usize> = HashMap::new();
    while i < src.len() {
        if i + 3 <= src.len() {
            let tri = [src[i], src[i + 1], src[i + 2]];
            if let Some(&prev) = head.get(&tri)
                && i > prev
                && i - prev <= u16::MAX as usize
            {
                let max_len = (src.len() - i).min(130);
                let mut mlen = 3usize;
                while mlen < max_len && src[prev + mlen] == src[i + mlen] {
                    mlen += 1;
                }
                if mlen >= 3 {
                    flush_lits(&mut out, &src[lit_start..i]);
                    out.push(0x80 | ((mlen - 3) as u8));
                    out.extend_from_slice(&((i - prev) as u16).to_le_bytes());
                    for k in i..i + mlen {
                        if k + 3 <= src.len() {
                            head.insert([src[k], src[k + 1], src[k + 2]], k);
                        }
                    }
                    i += mlen;
                    lit_start = i;
                    continue;
                }
            }
            head.insert(tri, i);
        }
        i += 1;
    }
    flush_lits(&mut out, &src[lit_start..]);
    out
}

/// Bounds-checked LZ77 block decompressor refusing compression bombs and invalid offsets.
pub fn decompress_lz_block(src: &[u8], expected_len: usize, max_len: usize) -> io::Result<Vec<u8>> {
    if expected_len > max_len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "luxpak entry exceeds max decompressed limit",
        ));
    }
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0usize;
    while i < src.len() {
        let tok = src[i];
        i += 1;
        if (tok & 0x80) == 0 {
            let count = usize::from(tok) + 1;
            if i + count > src.len() || out.len() + count > expected_len {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "luxpak literal overrun",
                ));
            }
            out.extend_from_slice(&src[i..i + count]);
            i += count;
        } else {
            if i + 2 > src.len() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "luxpak match header truncated",
                ));
            }
            let mlen = usize::from(tok & 0x7F) + 3;
            let dist = usize::from(u16::from_le_bytes([src[i], src[i + 1]]));
            i += 2;
            if dist == 0 || dist > out.len() || out.len() + mlen > expected_len {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "luxpak invalid match offset or overrun",
                ));
            }
            for _ in 0..mlen {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }
    if out.len() != expected_len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "luxpak uncompressed size mismatch",
        ));
    }
    Ok(out)
}

/// Writes all entries aligned to 4 KiB pages followed by the TOC and 20-byte footer.
pub fn write_luxpak(path: &Path, entries: &[LuxPakInput<'_>]) -> io::Result<Vec<LuxPakTocEntry>> {
    if entries.len() > MAX_TOC_ENTRIES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "too many entries for luxpak",
        ));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut f = File::create(path)?;
    f.write_all(LUXPAK_MAGIC)?;
    f.write_all(&1u32.to_le_bytes())?;
    let mut pos = 12usize;
    let zero_page = [0u8; LUXPAK_PAGE_SIZE];

    let mut toc = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.data.len() > MAX_DECOMPRESSED_ENTRY_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "entry exceeds 64 MiB limit",
            ));
        }
        let rem = pos % LUXPAK_PAGE_SIZE;
        if rem != 0 {
            let pad = LUXPAK_PAGE_SIZE - rem;
            f.write_all(&zero_page[..pad])?;
            pos += pad;
        }
        let offset = pos as u64;
        let compressed = compress_lz_block(entry.data);
        let digest = sha256_of(entry.data);
        f.write_all(&compressed)?;
        pos += compressed.len();
        toc.push(LuxPakTocEntry {
            id: entry.id,
            level: entry.level,
            kind: entry.kind,
            offset,
            compressed_len: compressed.len() as u32,
            uncompressed_len: entry.data.len() as u32,
            sha256: digest,
        });
    }

    let toc_offset = pos as u64;
    for item in &toc {
        f.write_all(item.id.as_bytes())?;
        f.write_all(&[item.level, item.kind as u8])?;
        f.write_all(&item.offset.to_le_bytes())?;
        f.write_all(&item.compressed_len.to_le_bytes())?;
        f.write_all(&item.uncompressed_len.to_le_bytes())?;
        f.write_all(&item.sha256)?;
    }
    f.write_all(&toc_offset.to_le_bytes())?;
    f.write_all(&(toc.len() as u32).to_le_bytes())?;
    f.write_all(LUXPAK_MAGIC)?;
    f.sync_all()?;
    Ok(toc)
}

/// Random-access streaming `.luxpak` reader (reads only header + TOC on `open`).
pub struct LuxPakReader {
    file: File,
    entries: HashMap<(Uuid, u8), LuxPakTocEntry>,
}

impl LuxPakReader {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let file_len = file.metadata()?.len();
        if file_len < 32 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "luxpak file truncated",
            ));
        }
        let mut head = [0u8; 12];
        file.read_exact(&mut head)?;
        if &head[..8] != LUXPAK_MAGIC {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid luxpak magic",
            ));
        }
        file.seek(SeekFrom::End(-20))?;
        let mut foot = [0u8; 20];
        file.read_exact(&mut foot)?;
        if &foot[12..20] != LUXPAK_MAGIC {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid luxpak footer magic",
            ));
        }
        let toc_offset = u64::from_le_bytes(foot[0..8].try_into().expect("8"));
        let count = u32::from_le_bytes(foot[8..12].try_into().expect("4")) as usize;
        if count > MAX_TOC_ENTRIES || toc_offset > file_len - 20 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "luxpak TOC bounds invalid",
            ));
        }
        let entry_bytes = 16usize + 2 + 8 + 4 + 4 + 32;
        let toc_bytes = count
            .checked_mul(entry_bytes)
            .and_then(|n| u64::try_from(n).ok())
            .and_then(|n| toc_offset.checked_add(n));
        if toc_bytes != Some(file_len - 20) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "luxpak TOC size mismatch",
            ));
        }
        file.seek(SeekFrom::Start(toc_offset))?;
        let mut entries = HashMap::with_capacity(count);
        let mut row = vec![0u8; entry_bytes];
        for _ in 0..count {
            file.read_exact(&mut row)?;
            let id = Uuid::from_bytes(row[0..16].try_into().expect("16"));
            let level = row[16];
            let kind = LuxPakEntryKind::from_u8(row[17])
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid entry kind"))?;
            let offset = u64::from_le_bytes(row[18..26].try_into().expect("8"));
            let compressed_len = u32::from_le_bytes(row[26..30].try_into().expect("4"));
            let uncompressed_len = u32::from_le_bytes(row[30..34].try_into().expect("4"));
            let mut sha256 = [0u8; 32];
            sha256.copy_from_slice(&row[34..66]);
            if u64::from(compressed_len) > MAX_COMPRESSED_ENTRY_BYTES
                || (uncompressed_len as usize) > MAX_DECOMPRESSED_ENTRY_BYTES
                || offset
                    .checked_add(u64::from(compressed_len))
                    .is_none_or(|end| end > toc_offset)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "luxpak entry bounds invalid or exceed data section",
                ));
            }
            entries.insert(
                (id, level),
                LuxPakTocEntry {
                    id,
                    level,
                    kind,
                    offset,
                    compressed_len,
                    uncompressed_len,
                    sha256,
                },
            );
        }
        Ok(Self { file, entries })
    }

    pub fn toc(&self) -> impl Iterator<Item = &LuxPakTocEntry> {
        self.entries.values()
    }

    /// Streams, decompresses, and SHA-256 verifies a single LOD/mip entry without reading other entries.
    pub fn read_entry(&mut self, id: Uuid, level: u8) -> io::Result<Vec<u8>> {
        let meta = self
            .entries
            .get(&(id, level))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "luxpak entry missing"))?
            .clone();
        self.file.seek(SeekFrom::Start(meta.offset))?;
        let mut buf = vec![0u8; meta.compressed_len as usize];
        self.file.read_exact(&mut buf)?;
        let raw = decompress_lz_block(
            &buf,
            meta.uncompressed_len as usize,
            MAX_DECOMPRESSED_ENTRY_BYTES,
        )?;
        if sha256_of(&raw) != meta.sha256 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "luxpak SHA-256 verification failed",
            ));
        }
        Ok(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luxpak_4kib_alignment_streaming_lod2_and_bomb_rejection() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("test_pack_{nanos}.luxpak"));
        let mesh_id = Uuid::from_u128(0xABCD);
        let lod0_data = vec![0x42u8; 16_384];
        let lod2_data = b"LOD2_STREAMED_PAYLOAD_VERIFIED_OK".repeat(8);
        let toc = write_luxpak(
            &path,
            &[
                LuxPakInput {
                    id: mesh_id,
                    level: 0,
                    kind: LuxPakEntryKind::MeshLod,
                    data: &lod0_data,
                },
                LuxPakInput {
                    id: mesh_id,
                    level: 2,
                    kind: LuxPakEntryKind::MeshLod,
                    data: &lod2_data,
                },
            ],
        )
        .unwrap();
        assert_eq!(toc[0].offset % (LUXPAK_PAGE_SIZE as u64), 0);
        assert_eq!(toc[1].offset % (LUXPAK_PAGE_SIZE as u64), 0);

        let mut reader = LuxPakReader::open(&path).unwrap();
        let got_lod2 = reader.read_entry(mesh_id, 2).unwrap();
        assert_eq!(got_lod2, lod2_data);

        // Corrupt a byte inside LOD2 compressed data -> must reject via LZ or SHA-256!
        let mut raw_file = fs::read(&path).unwrap();
        let corrupt_at = toc[1].offset as usize + 2;
        raw_file[corrupt_at] ^= 0xFF;
        fs::write(&path, &raw_file).unwrap();
        let mut corrupt_reader = LuxPakReader::open(&path).unwrap();
        assert!(corrupt_reader.read_entry(mesh_id, 2).is_err());

        // Compression bomb check: claiming 100 MiB output rejected cleanly.
        assert!(
            decompress_lz_block(&[0, 1], 100 * 1024 * 1024, MAX_DECOMPRESSED_ENTRY_BYTES).is_err()
        );

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn luxpak_rejects_crafted_toc_overflow_and_oversized_entry_lengths() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("test_pack_overflow_{nanos}.luxpak"));
        let id = Uuid::from_u128(0x1234);
        write_luxpak(
            &path,
            &[LuxPakInput {
                id,
                level: 0,
                kind: LuxPakEntryKind::Raw,
                data: b"safe-payload",
            }],
        )
        .unwrap();

        let mut bytes = fs::read(&path).unwrap();
        let toc_offset = u64::from_le_bytes(
            bytes[bytes.len() - 20..bytes.len() - 12]
                .try_into()
                .unwrap(),
        ) as usize;
        // Write u64::MAX - 4 as entry offset to test checked_add guard against wraparound.
        bytes[toc_offset + 18..toc_offset + 26].copy_from_slice(&(u64::MAX - 4).to_le_bytes());
        fs::write(&path, &bytes).unwrap();
        assert!(LuxPakReader::open(&path).is_err());

        let _ = fs::remove_file(&path);
    }
}
