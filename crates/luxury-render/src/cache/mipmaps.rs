use crate::sprite::SpriteTexture;
use std::sync::OnceLock;

/// One mipmap level of an RGBA8 sRGB texture, generated in linear light.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MipLevel {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Generates a full mipmap chain down to 1×1 by linear box filtering, suitable
/// for non-color data textures (normal maps, metallic-roughness, ambient occlusion).
pub fn generate_linear_mipmaps(width: u32, height: u32, rgba: &[u8]) -> Vec<MipLevel> {
    let mut levels = Vec::new();
    let mut cur_w = width;
    let mut cur_h = height;
    let mut cur_data = rgba.to_vec();
    while cur_w > 1 || cur_h > 1 {
        let next_w = (cur_w / 2).max(1);
        let next_h = (cur_h / 2).max(1);
        let mut next_data = Vec::with_capacity((next_w * next_h * 4) as usize);
        for y in 0..next_h {
            let sy0 = ((y * 2).min(cur_h - 1) * cur_w) as usize;
            let sy1 = ((y * 2 + 1).min(cur_h - 1) * cur_w) as usize;
            for x in 0..next_w {
                let sx0 = (x * 2).min(cur_w - 1) as usize;
                let sx1 = (x * 2 + 1).min(cur_w - 1) as usize;
                let i00 = (sy0 + sx0) * 4;
                let i10 = (sy0 + sx1) * 4;
                let i01 = (sy1 + sx0) * 4;
                let i11 = (sy1 + sx1) * 4;
                for c in 0..4 {
                    let avg = (u16::from(cur_data[i00 + c])
                        + u16::from(cur_data[i10 + c])
                        + u16::from(cur_data[i01 + c])
                        + u16::from(cur_data[i11 + c])
                        + 2)
                        / 4;
                    next_data.push(avg as u8);
                }
            }
        }
        levels.push(MipLevel {
            width: cur_w,
            height: cur_h,
            rgba: cur_data,
        });
        cur_w = next_w;
        cur_h = next_h;
        cur_data = next_data;
    }
    levels.push(MipLevel {
        width: cur_w,
        height: cur_h,
        rgba: cur_data,
    });
    levels
}

fn srgb_to_linear_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let s = i as f32 / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        })
    })
}

fn linear_to_srgb_lut() -> &'static [u8; 4096] {
    static LUT: OnceLock<[u8; 4096]> = OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let l = i as f32 / 4095.0;
            let s = if l <= 0.0031308 {
                l * 12.92
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            };
            (s * 255.0).round().clamp(0.0, 255.0) as u8
        })
    })
}

/// Generates a full mipmap chain down to 1×1, averaging RGB in linear light
/// so sRGB textures keep accurate brightness and avoid distance shimmering.
pub fn generate_srgb_mipmaps(width: u32, height: u32, rgba: &[u8]) -> Vec<MipLevel> {
    let mut levels = Vec::new();
    let mut cur_w = width;
    let mut cur_h = height;
    let mut cur_data = rgba.to_vec();
    let s2l = srgb_to_linear_lut();
    let l2s = linear_to_srgb_lut();
    while cur_w > 1 || cur_h > 1 {
        let next_w = (cur_w / 2).max(1);
        let next_h = (cur_h / 2).max(1);
        let mut next_data = Vec::with_capacity((next_w * next_h * 4) as usize);
        for y in 0..next_h {
            let sy0 = ((y * 2).min(cur_h - 1) * cur_w) as usize;
            let sy1 = ((y * 2 + 1).min(cur_h - 1) * cur_w) as usize;
            for x in 0..next_w {
                let sx0 = (x * 2).min(cur_w - 1) as usize;
                let sx1 = (x * 2 + 1).min(cur_w - 1) as usize;
                let i00 = (sy0 + sx0) * 4;
                let i10 = (sy0 + sx1) * 4;
                let i01 = (sy1 + sx0) * 4;
                let i11 = (sy1 + sx1) * 4;
                let r = (s2l[cur_data[i00] as usize]
                    + s2l[cur_data[i10] as usize]
                    + s2l[cur_data[i01] as usize]
                    + s2l[cur_data[i11] as usize])
                    * 0.25;
                let g = (s2l[cur_data[i00 + 1] as usize]
                    + s2l[cur_data[i10 + 1] as usize]
                    + s2l[cur_data[i01 + 1] as usize]
                    + s2l[cur_data[i11 + 1] as usize])
                    * 0.25;
                let b = (s2l[cur_data[i00 + 2] as usize]
                    + s2l[cur_data[i10 + 2] as usize]
                    + s2l[cur_data[i01 + 2] as usize]
                    + s2l[cur_data[i11 + 2] as usize])
                    * 0.25;
                let a = (u16::from(cur_data[i00 + 3])
                    + u16::from(cur_data[i10 + 3])
                    + u16::from(cur_data[i01 + 3])
                    + u16::from(cur_data[i11 + 3])
                    + 2)
                    / 4;
                next_data.push(l2s[(r.clamp(0.0, 1.0) * 4095.0).round() as usize]);
                next_data.push(l2s[(g.clamp(0.0, 1.0) * 4095.0).round() as usize]);
                next_data.push(l2s[(b.clamp(0.0, 1.0) * 4095.0).round() as usize]);
                next_data.push(a as u8);
            }
        }
        levels.push(MipLevel {
            width: cur_w,
            height: cur_h,
            rgba: cur_data,
        });
        cur_w = next_w;
        cur_h = next_h;
        cur_data = next_data;
    }
    levels.push(MipLevel {
        width: cur_w,
        height: cur_h,
        rgba: cur_data,
    });
    levels
}

pub(super) fn hash_texture_content(texture: &SpriteTexture) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    mix(&mut h, &texture.width.to_le_bytes());
    mix(&mut h, &texture.height.to_le_bytes());
    mix(&mut h, &texture.rgba);
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_srgb_mipmaps_down_to_1x1_in_linear_space() {
        // 4x4 checkerboard of sRGB 0 and 255: linear average is 0.5 -> sRGB ~188 (not 128!).
        let mut rgba = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4u32 {
            for x in 0..4u32 {
                let v = if (x + y) % 2 == 0 { 255 } else { 0 };
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let levels = generate_srgb_mipmaps(4, 4, &rgba);
        assert_eq!(levels.len(), 3);
        assert_eq!((levels[0].width, levels[0].height), (4, 4));
        assert_eq!((levels[1].width, levels[1].height), (2, 2));
        assert_eq!((levels[2].width, levels[2].height), (1, 1));
        let mip1_r = levels[1].rgba[0];
        assert!(
            mip1_r.abs_diff(188) <= 2,
            "sRGB linear-space downsample of 0/255 should be ~188, got {mip1_r}"
        );
        assert_eq!(levels[2].rgba, vec![mip1_r, mip1_r, mip1_r, 255]);
    }
}
