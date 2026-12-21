//! Bit-level serialization with varints, bounded byte slices, quantized cell-local
//! positions (`24` bits/axis -> sub-millimeter over `64 m` cells), and `Smallest-3` quaternions.

use glam::Quat;
use std::fmt;

const INV_SQRT2: f32 = std::f32::consts::FRAC_1_SQRT_2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BitError {
    UnexpectedEof,
    InvalidVarint,
    BudgetExceeded,
    InvalidBitCount,
}

impl fmt::Display for BitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => f.write_str("unexpected end of bitstream"),
            Self::InvalidVarint => f.write_str("malformed or overflowing varint"),
            Self::BudgetExceeded => f.write_str("bitstream payload exceeded budget"),
            Self::InvalidBitCount => f.write_str("invalid bit count requested"),
        }
    }
}

impl std::error::Error for BitError {}

/// Bit-level encoder accumulating bits in LSB-first order within bytes.
#[derive(Debug, Clone, Default)]
pub struct BitWriter {
    bytes: Vec<u8>,
    bit_pos: usize,
}

impl BitWriter {
    pub fn with_capacity_bytes(cap: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(cap),
            bit_pos: 0,
        }
    }

    pub fn bits_written(&self) -> usize {
        self.bit_pos
    }

    pub fn byte_len(&self) -> usize {
        self.bit_pos.div_ceil(8)
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn write_bool(&mut self, value: bool) {
        self.write_bit(u8::from(value));
    }

    fn write_bit(&mut self, bit: u8) {
        let byte_idx = self.bit_pos >> 3;
        let bit_idx = self.bit_pos & 7;
        if byte_idx >= self.bytes.len() {
            self.bytes.push(0);
        }
        if (bit & 1) != 0 {
            self.bytes[byte_idx] |= 1u8 << bit_idx;
        }
        self.bit_pos += 1;
    }

    pub fn write_bits(&mut self, value: u64, count: u8) -> Result<(), BitError> {
        if count == 0 || count > 64 {
            return Err(BitError::InvalidBitCount);
        }
        for i in 0..count {
            self.write_bit(((value >> i) & 1) as u8);
        }
        Ok(())
    }

    pub fn write_u8(&mut self, v: u8) {
        let _ = self.write_bits(u64::from(v), 8);
    }

    pub fn write_u16(&mut self, v: u16) {
        let _ = self.write_bits(u64::from(v), 16);
    }

    pub fn write_u32(&mut self, v: u32) {
        let _ = self.write_bits(u64::from(v), 32);
    }

    pub fn write_u64(&mut self, v: u64) {
        let _ = self.write_bits(v, 64);
    }

    pub fn write_i32(&mut self, v: i32) {
        let _ = self.write_bits(u64::from(v as u32), 32);
    }

    pub fn write_f32(&mut self, v: f32) {
        self.write_u32(v.to_bits());
    }

    /// LEB128 unsigned varint (`1..=10` bytes).
    pub fn write_var_u64(&mut self, mut value: u64) {
        loop {
            let mut byte = (value & 0x7F) as u8;
            value >>= 7;
            if value != 0 {
                byte |= 0x80;
            }
            self.write_u8(byte);
            if value == 0 {
                break;
            }
        }
    }

    pub fn write_bytes(&mut self, data: &[u8]) {
        self.write_var_u64(data.len() as u64);
        for &b in data {
            self.write_u8(b);
        }
    }

    pub fn write_f32_quantized(
        &mut self,
        val: f32,
        min: f32,
        max: f32,
        bits: u8,
    ) -> Result<(), BitError> {
        if bits == 0 || bits > 24 || max <= min {
            return Err(BitError::InvalidBitCount);
        }
        let max_q = (1u64 << bits) - 1;
        let t = ((val - min) / (max - min)).clamp(0.0, 1.0);
        let q = (t * (max_q as f32)).round() as u64;
        self.write_bits(q.min(max_q), bits)
    }

    /// Quantizes cell-local coordinates `[-cell_size, +cell_size]` into `3 x 24` bits (`< 0.01 mm` error).
    pub fn write_cell_pos_i24(&mut self, local_m: [f32; 3], cell_size: f32) {
        let span = cell_size.max(1.0);
        for v in local_m {
            let _ = self.write_f32_quantized(v, -span, span, 24);
        }
    }

    /// Smallest-3 quaternion encoding: `2` bits index + `3 x 15` bits (`47` bits total, `< 0.0005` rad).
    pub fn write_quat_smallest3(&mut self, mut q: Quat) {
        q = if q.length_squared() > 1e-12 {
            q.normalize()
        } else {
            Quat::IDENTITY
        };
        let arr = [q.x, q.y, q.z, q.w];
        let mut best_i = 0usize;
        let mut best_abs = arr[0].abs();
        for (i, &v) in arr.iter().enumerate().skip(1) {
            if v.abs() > best_abs {
                best_abs = v.abs();
                best_i = i;
            }
        }
        let sign = if arr[best_i] < 0.0 { -1.0 } else { 1.0 };
        let _ = self.write_bits(best_i as u64, 2);
        let max_q = (1u32 << 15) - 1;
        for (i, &val) in arr.iter().enumerate() {
            if i == best_i {
                continue;
            }
            let t = (((val * sign) / INV_SQRT2).clamp(-1.0, 1.0) + 1.0) * 0.5;
            let qv = (t * (max_q as f32)).round() as u64;
            let _ = self.write_bits(qv.min(u64::from(max_q)), 15);
        }
    }
}

/// Bounds-checked bit-level decoder.
#[derive(Debug, Clone)]
pub struct BitReader<'a> {
    bytes: &'a [u8],
    bit_pos: usize,
    total_bits: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            bit_pos: 0,
            total_bits: bytes.len().saturating_mul(8),
        }
    }

    pub fn remaining_bits(&self) -> usize {
        self.total_bits.saturating_sub(self.bit_pos)
    }

    pub fn read_bool(&mut self) -> Result<bool, BitError> {
        Ok(self.read_bits(1)? != 0)
    }

    pub fn read_bits(&mut self, count: u8) -> Result<u64, BitError> {
        if count == 0 || count > 64 {
            return Err(BitError::InvalidBitCount);
        }
        if self.bit_pos.saturating_add(usize::from(count)) > self.total_bits {
            return Err(BitError::UnexpectedEof);
        }
        let mut out = 0u64;
        for i in 0..count {
            let byte = self.bytes[self.bit_pos >> 3];
            let bit = (byte >> (self.bit_pos & 7)) & 1;
            out |= u64::from(bit) << i;
            self.bit_pos += 1;
        }
        Ok(out)
    }

    pub fn read_u8(&mut self) -> Result<u8, BitError> {
        Ok(self.read_bits(8)? as u8)
    }

    pub fn read_u16(&mut self) -> Result<u16, BitError> {
        Ok(self.read_bits(16)? as u16)
    }

    pub fn read_u32(&mut self) -> Result<u32, BitError> {
        Ok(self.read_bits(32)? as u32)
    }

    pub fn read_u64(&mut self) -> Result<u64, BitError> {
        self.read_bits(64)
    }

    pub fn read_i32(&mut self) -> Result<i32, BitError> {
        Ok(self.read_bits(32)? as u32 as i32)
    }

    pub fn read_f32(&mut self) -> Result<f32, BitError> {
        Ok(f32::from_bits(self.read_u32()?))
    }

    pub fn read_var_u64(&mut self) -> Result<u64, BitError> {
        let mut out = 0u64;
        let mut shift = 0u32;
        for _ in 0..10 {
            let b = self.read_u8()?;
            out |= u64::from(b & 0x7F) << shift;
            if (b & 0x80) == 0 {
                return Ok(out);
            }
            shift += 7;
        }
        Err(BitError::InvalidVarint)
    }

    pub fn read_bytes(&mut self, max_len: usize) -> Result<Vec<u8>, BitError> {
        let len = usize::try_from(self.read_var_u64()?).map_err(|_| BitError::BudgetExceeded)?;
        if len > max_len {
            return Err(BitError::BudgetExceeded);
        }
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            out.push(self.read_u8()?);
        }
        Ok(out)
    }

    pub fn read_f32_quantized(&mut self, min: f32, max: f32, bits: u8) -> Result<f32, BitError> {
        if bits == 0 || bits > 24 || max <= min {
            return Err(BitError::InvalidBitCount);
        }
        let max_q = (1u64 << bits) - 1;
        let q = self.read_bits(bits)?;
        let t = (q as f32) / (max_q as f32);
        Ok(min + t * (max - min))
    }

    pub fn read_cell_pos_i24(&mut self, cell_size: f32) -> Result<[f32; 3], BitError> {
        let span = cell_size.max(1.0);
        Ok([
            self.read_f32_quantized(-span, span, 24)?,
            self.read_f32_quantized(-span, span, 24)?,
            self.read_f32_quantized(-span, span, 24)?,
        ])
    }

    pub fn read_quat_smallest3(&mut self) -> Result<Quat, BitError> {
        let best_i = usize::try_from(self.read_bits(2)?).unwrap_or(3) & 3;
        let max_q = ((1u32 << 15) - 1) as f32;
        let mut vals = [0.0f32; 4];
        let mut sum_sq = 0.0f32;
        for (i, slot) in vals.iter_mut().enumerate() {
            if i == best_i {
                continue;
            }
            let qv = self.read_bits(15)? as f32;
            let comp = ((qv / max_q) * 2.0 - 1.0) * INV_SQRT2;
            *slot = comp;
            sum_sq += comp * comp;
        }
        vals[best_i] = (1.0 - sum_sq).max(0.0).sqrt();
        Ok(Quat::from_xyzw(vals[0], vals[1], vals[2], vals[3]).normalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_3;

    #[test]
    fn bitstream_roundtrips_varints_cell_pos_smallest3_and_rejects_truncation() {
        let mut w = BitWriter::with_capacity_bytes(64);
        w.write_bool(true);
        w.write_bool(false);
        w.write_var_u64(300_000_001);
        let pos = [-18.4321, 3.125, 61.998];
        w.write_cell_pos_i24(pos, 64.0);
        let rot = Quat::from_euler(glam::EulerRot::YXZ, 1.15, -0.42, FRAC_PI_3);
        w.write_quat_smallest3(rot);
        w.write_bytes(b"luxury-net");

        let bytes = w.into_bytes();
        let mut r = BitReader::new(&bytes);
        assert!(r.read_bool().unwrap());
        assert!(!r.read_bool().unwrap());
        assert_eq!(r.read_var_u64().unwrap(), 300_000_001);
        let dpos = r.read_cell_pos_i24(64.0).unwrap();
        for i in 0..3 {
            assert!((dpos[i] - pos[i]).abs() < 1e-4);
        }
        let drot = r.read_quat_smallest3().unwrap();
        assert!(rot.angle_between(drot) < 5e-4);
        assert_eq!(r.read_bytes(64).unwrap(), b"luxury-net");

        // Truncated or oversized payload never panics.
        let mut bad = BitReader::new(&bytes[..3]);
        assert!(bad.read_bytes(64).is_err() || bad.read_cell_pos_i24(64.0).is_err());
    }
}
