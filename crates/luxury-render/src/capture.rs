//! Windowless RIFF/AVI (24-bit uncompressed BGR DIB) video capture writer.
//! Uses pure `std::io` with `unsafe_code = "forbid"` so every GPU test can
//! record directly playable Windows video without external encoders.
use std::{
    fs::File,
    io::{self, BufWriter, Seek, SeekFrom, Write},
    path::Path,
};

const MAX_DIMENSION: u32 = 4096;
const MAX_FPS: u32 = 240;
/// Keep RIFF offsets safely below the 2 GiB signed 32-bit AVI ceiling.
const MAX_AVI_BYTES: u64 = 1_500_000_000;

const RIFF_SIZE_OFFSET: u64 = 4;
const TOTAL_FRAMES_OFFSET: u64 = 48;
const STREAM_LENGTH_OFFSET: u64 = 140;
const MOVI_SIZE_OFFSET: u64 = 216;
const HEADER_TOTAL_BYTES: u64 = 224;

/// Summary produced once [`AviWriter::finish`] completes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AviSummary {
    pub frames: u32,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub total_bytes: u64,
}

/// Streaming writer for standard 24-bit BGR uncompressed `.avi` files with an `idx1` index.
pub struct AviWriter {
    writer: BufWriter<File>,
    width: u32,
    height: u32,
    fps: u32,
    stride: usize,
    frame_bytes: u32,
    frames: u32,
    bytes_written: u64,
    scratch: Vec<u8>,
    finished: bool,
}

impl AviWriter {
    /// Creates a new AVI file at `path` for RGBA8 frames of `width x height` at `fps`.
    pub fn create(path: impl AsRef<Path>, width: u32, height: u32, fps: u32) -> io::Result<Self> {
        if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("AVI dimensions must be in 1..={MAX_DIMENSION}, got {width}x{height}"),
            ));
        }
        if fps == 0 || fps > MAX_FPS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("AVI fps must be in 1..={MAX_FPS}, got {fps}"),
            ));
        }
        let row_bytes = (width as usize) * 3;
        let stride = (row_bytes + 3) & !3;
        let frame_bytes_usize = stride
            .checked_mul(height as usize)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "frame buffer overflow"))?;
        let frame_bytes = u32::try_from(frame_bytes_usize)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame exceeds u32 bytes"))?;

        let file = File::create(path)?;
        let mut writer = BufWriter::with_capacity(256 * 1024, file);
        write_initial_headers(&mut writer, width, height, fps, frame_bytes)?;

        Ok(Self {
            writer,
            width,
            height,
            fps,
            stride,
            frame_bytes,
            frames: 0,
            bytes_written: HEADER_TOTAL_BYTES,
            scratch: vec![0u8; frame_bytes_usize],
            finished: false,
        })
    }

    /// Appends one tightly packed top-down RGBA8 frame (`width * height * 4` bytes).
    pub fn write_rgba_frame(&mut self, rgba: &[u8]) -> io::Result<()> {
        let expected_rgba = (self.width as usize) * (self.height as usize) * 4;
        if rgba.len() != expected_rgba {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "expected {expected_rgba} RGBA bytes ({}x{}), got {}",
                    self.width,
                    self.height,
                    rgba.len()
                ),
            ));
        }
        let next_total = self.bytes_written + 8 + u64::from(self.frame_bytes) + 16;
        if next_total > MAX_AVI_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "AVI capture exceeded safe 1.5 GiB RIFF ceiling",
            ));
        }

        // DIB BGR24 stores scanlines bottom-to-top with 4-byte row alignment.
        let w = self.width as usize;
        let h = self.height as usize;
        for y in 0..h {
            let src_row = &rgba[y * w * 4..(y + 1) * w * 4];
            let dst_y = h - 1 - y;
            let dst_row = &mut self.scratch[dst_y * self.stride..dst_y * self.stride + w * 3];
            for (src_px, dst_px) in src_row
                .as_chunks::<4>()
                .0
                .iter()
                .zip(dst_row.as_chunks_mut::<3>().0.iter_mut())
            {
                dst_px[0] = src_px[2];
                dst_px[1] = src_px[1];
                dst_px[2] = src_px[0];
            }
        }

        self.writer.write_all(b"00db")?;
        self.writer.write_all(&self.frame_bytes.to_le_bytes())?;
        self.writer.write_all(&self.scratch)?;
        self.frames = self.frames.checked_add(1).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "frame count exceeded u32::MAX")
        })?;
        self.bytes_written += 8 + u64::from(self.frame_bytes);
        Ok(())
    }

    /// Finalizes `idx1` and RIFF headers, flushes, and returns capture summary.
    pub fn finish(mut self) -> io::Result<AviSummary> {
        let total_bytes = self.finalize_internal()?;
        self.finished = true;
        Ok(AviSummary {
            frames: self.frames,
            width: self.width,
            height: self.height,
            fps: self.fps,
            total_bytes,
        })
    }

    fn finalize_internal(&mut self) -> io::Result<u64> {
        let idx_payload = u32::try_from(u64::from(self.frames) * 16)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "idx1 size overflow"))?;
        self.writer.write_all(b"idx1")?;
        self.writer.write_all(&idx_payload.to_le_bytes())?;

        let chunk_stride = 8u64 + u64::from(self.frame_bytes);
        for i in 0..self.frames {
            let offset = u32::try_from(4u64 + u64::from(i) * chunk_stride)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "movi offset overflow"))?;
            self.writer.write_all(b"00db")?;
            // 0x10 == AVIIF_KEYFRAME
            self.writer.write_all(&0x0000_0010u32.to_le_bytes())?;
            self.writer.write_all(&offset.to_le_bytes())?;
            self.writer.write_all(&self.frame_bytes.to_le_bytes())?;
        }
        self.writer.flush()?;

        let movi_size = u32::try_from(4u64 + u64::from(self.frames) * chunk_stride)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "movi payload exceeds u32"))?;
        let total_bytes = self.bytes_written + 8 + u64::from(idx_payload);
        let riff_size = u32::try_from(total_bytes - 8)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "RIFF payload exceeds u32"))?;

        let file = self.writer.get_mut();
        patch_u32(file, RIFF_SIZE_OFFSET, riff_size)?;
        patch_u32(file, TOTAL_FRAMES_OFFSET, self.frames)?;
        patch_u32(file, STREAM_LENGTH_OFFSET, self.frames)?;
        patch_u32(file, MOVI_SIZE_OFFSET, movi_size)?;
        file.flush()?;
        Ok(total_bytes)
    }
}

impl Drop for AviWriter {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.finalize_internal();
        }
    }
}

fn patch_u32(file: &mut File, offset: u64, value: u32) -> io::Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(&value.to_le_bytes())
}

fn write_initial_headers(
    w: &mut impl Write,
    width: u32,
    height: u32,
    fps: u32,
    frame_bytes: u32,
) -> io::Result<()> {
    let us_per_frame = (1_000_000u32 / fps).max(1);
    let max_bytes_per_sec = frame_bytes.saturating_mul(fps);

    // RIFF header (12 bytes: 0..12)
    w.write_all(b"RIFF")?;
    w.write_all(&0u32.to_le_bytes())?; // patched at RIFF_SIZE_OFFSET (4)
    w.write_all(b"AVI ")?;

    // LIST hdrl (12 + 64 + 116 = 192 bytes; payload = 192) -> offsets 12..224
    // Let's keep exact byte offsets explicit and verified by unit tests:
    // avih chunk = 8 + 56 = 64 bytes (offset 24..88)
    // strl LIST = 12 + (8 + 56) + (8 + 40) = 124 bytes (offset 88..212? Let's write 4 + 64 + 124 = 192)
    w.write_all(b"LIST")?;
    w.write_all(&(4u32 + 64 + 124).to_le_bytes())?;
    w.write_all(b"hdrl")?;

    // avih chunk: tag+size at 24..32, payload starts at 32; dwTotalFrames at 32+16 = 48!
    w.write_all(b"avih")?;
    w.write_all(&56u32.to_le_bytes())?;
    w.write_all(&us_per_frame.to_le_bytes())?; // +0 dwMicroSecPerFrame
    w.write_all(&max_bytes_per_sec.to_le_bytes())?; // +4 dwMaxBytesPerSec
    w.write_all(&0u32.to_le_bytes())?; // +8 dwPaddingGranularity
    w.write_all(&0x0000_0010u32.to_le_bytes())?; // +12 dwFlags (AVIF_HASINDEX)
    w.write_all(&0u32.to_le_bytes())?; // +16 dwTotalFrames -> offset 48!
    w.write_all(&0u32.to_le_bytes())?; // +20 dwInitialFrames
    w.write_all(&1u32.to_le_bytes())?; // +24 dwStreams
    w.write_all(&frame_bytes.to_le_bytes())?; // +28 dwSuggestedBufferSize
    w.write_all(&width.to_le_bytes())?; // +32 dwWidth
    w.write_all(&height.to_le_bytes())?; // +36 dwHeight
    w.write_all(&[0u8; 16])?; // +40 dwReserved[4] (ends at offset 88)

    // LIST strl: offset 88..212 (124 bytes total, payload = 116)
    w.write_all(b"LIST")?;
    w.write_all(&116u32.to_le_bytes())?;
    w.write_all(b"strl")?; // offset 100

    // strh chunk: tag+size at 100..108, payload at 108..164; dwLength at 108+32 = 140!
    w.write_all(b"strh")?;
    w.write_all(&56u32.to_le_bytes())?;
    w.write_all(b"vids")?; // +0 fccType
    w.write_all(b"DIB ")?; // +4 fccHandler
    w.write_all(&0u32.to_le_bytes())?; // +8 dwFlags
    w.write_all(&0u16.to_le_bytes())?; // +12 wPriority
    w.write_all(&0u16.to_le_bytes())?; // +14 wLanguage
    w.write_all(&0u32.to_le_bytes())?; // +16 dwInitialFrames
    w.write_all(&1u32.to_le_bytes())?; // +20 dwScale
    w.write_all(&fps.to_le_bytes())?; // +24 dwRate
    w.write_all(&0u32.to_le_bytes())?; // +28 dwStart
    w.write_all(&0u32.to_le_bytes())?; // +32 dwLength -> offset 140!
    w.write_all(&frame_bytes.to_le_bytes())?; // +36 dwSuggestedBufferSize
    w.write_all(&0xFFFF_FFFFu32.to_le_bytes())?; // +40 dwQuality (-1)
    w.write_all(&0u32.to_le_bytes())?; // +44 dwSampleSize
    w.write_all(&0i16.to_le_bytes())?; // +48 rcFrame.left
    w.write_all(&0i16.to_le_bytes())?; // +50 rcFrame.top
    w.write_all(&(width as i16).to_le_bytes())?; // +52 rcFrame.right
    w.write_all(&(height as i16).to_le_bytes())?; // +54 rcFrame.bottom (ends at offset 164)

    // strf chunk (BITMAPINFOHEADER 40 bytes): offset 164..212? Wait:
    // hdrl ended at 212! Let's recount: 12 + 8 + 192 = 212!
    // Wait: if hdrl ends at 212, then movi starts at 212!
    // Check MOVI_SIZE_OFFSET! 212 + 4 = 216, HEADER_TOTAL_BYTES = 224!
    w.write_all(b"strf")?;
    w.write_all(&40u32.to_le_bytes())?;
    w.write_all(&40u32.to_le_bytes())?; // biSize
    w.write_all(&(width as i32).to_le_bytes())?; // biWidth
    w.write_all(&(height as i32).to_le_bytes())?; // biHeight (>0 => bottom-up)
    w.write_all(&1u16.to_le_bytes())?; // biPlanes
    w.write_all(&24u16.to_le_bytes())?; // biBitCount
    w.write_all(&0u32.to_le_bytes())?; // biCompression (BI_RGB)
    w.write_all(&frame_bytes.to_le_bytes())?; // biSizeImage
    w.write_all(&0i32.to_le_bytes())?; // biXPelsPerMeter
    w.write_all(&0i32.to_le_bytes())?; // biYPelsPerMeter
    w.write_all(&0u32.to_le_bytes())?; // biClrUsed
    w.write_all(&0u32.to_le_bytes())?; // biClrImportant (ends at 212)

    // LIST movi: 212..224 -> movi size at 216, data starts at 224!
    w.write_all(b"LIST")?;
    w.write_all(&0u32.to_le_bytes())?; // patched at MOVI_SIZE_OFFSET
    w.write_all(b"movi")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_dimensions_fps_and_mismatched_buffer() {
        let path = std::env::temp_dir().join("luxury-avi-invalid.avi");
        assert!(AviWriter::create(&path, 0, 16, 30).is_err());
        assert!(AviWriter::create(&path, 16, 0, 30).is_err());
        assert!(AviWriter::create(&path, 5000, 16, 30).is_err());
        assert!(AviWriter::create(&path, 16, 16, 0).is_err());
        assert!(AviWriter::create(&path, 16, 16, 300).is_err());

        let mut writer = AviWriter::create(&path, 4, 2, 30).unwrap();
        assert!(writer.write_rgba_frame(&[0u8; 8]).is_err());
        drop(writer);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn writes_valid_riff_avi_with_aligned_bgr_and_idx1() {
        let path = std::env::temp_dir().join("luxury-avi-valid.avi");
        // Width 5 -> 5*3 = 15 bytes, aligned to stride 16 (tests padding!). Height 2 -> 32 bytes/frame.
        let mut writer = AviWriter::create(&path, 5, 2, 60).unwrap();
        let mut frame = vec![0u8; 5 * 2 * 4];
        // Top row (y=0), pixel x=0: R=10, G=20, B=30 -> bottom-up row 1 in DIB, BGR=(30,20,10).
        frame[0..4].copy_from_slice(&[10, 20, 30, 255]);
        // Bottom row (y=1), pixel x=0: R=200, G=150, B=100 -> bottom-up row 0 in DIB, BGR=(100,150,200).
        frame[5 * 4..5 * 4 + 4].copy_from_slice(&[200, 150, 100, 255]);

        writer.write_rgba_frame(&frame).unwrap();
        writer.write_rgba_frame(&frame).unwrap();
        writer.write_rgba_frame(&frame).unwrap();
        let summary = writer.finish().unwrap();
        assert_eq!(summary.frames, 3);
        assert_eq!(summary.width, 5);
        assert_eq!(summary.height, 2);
        assert_eq!(summary.fps, 60);

        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len() as u64, summary.total_bytes);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"AVI ");
        let riff_size = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        assert_eq!(u64::from(riff_size) + 8, summary.total_bytes);
        assert_eq!(
            u32::from_le_bytes(bytes[48..52].try_into().unwrap()),
            3,
            "avih.dwTotalFrames"
        );
        assert_eq!(
            u32::from_le_bytes(bytes[140..144].try_into().unwrap()),
            3,
            "strh.dwLength"
        );
        assert_eq!(&bytes[212..216], b"LIST");
        assert_eq!(&bytes[220..224], b"movi");
        assert_eq!(&bytes[224..228], b"00db");
        // Verify bottom-up BGR pixel ordering inside first frame payload (starts at byte 232).
        assert_eq!(&bytes[232..235], &[100, 150, 200]);
        assert_eq!(&bytes[232 + 16..232 + 19], &[30, 20, 10]);

        let idx1_start = 224 + 3 * (8 + 32);
        assert_eq!(&bytes[idx1_start..idx1_start + 4], b"idx1");
        assert_eq!(
            u32::from_le_bytes(bytes[idx1_start + 4..idx1_start + 8].try_into().unwrap()),
            3 * 16
        );
        let _ = std::fs::remove_file(&path);
    }
}
