//! Wallpaper Engine `.tex` textures (TEXV0005 / TEXI0001 / TEXB000x / TEXS000x).
//! Supports RGBA8888, RG88, R8, DXT1/3/5, LZ4 compression, embedded
//! PNG/JPEG (FreeImage) data and sprite-sheet animations.

use std::io::{Cursor, Read};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Rgba8,
    Rg8,
    R8,
    Dxt1,
    Dxt3,
    Dxt5,
}

impl Format {
    fn from_code(c: u32) -> Format {
        match c {
            4 => Format::Dxt5,
            6 => Format::Dxt3,
            7 => Format::Dxt1,
            8 => Format::Rg8,
            9 => Format::R8,
            _ => Format::Rgba8,
        }
    }
    pub fn is_compressed(self) -> bool {
        matches!(self, Format::Dxt1 | Format::Dxt3 | Format::Dxt5)
    }
    /// Bytes for a w*h image.
    pub fn size(self, w: u32, h: u32) -> usize {
        let (w, h) = (w as usize, h as usize);
        match self {
            Format::Rgba8 => w * h * 4,
            Format::Rg8 => w * h * 2,
            Format::R8 => w * h,
            Format::Dxt1 => w.div_ceil(4) * h.div_ceil(4) * 8,
            Format::Dxt3 | Format::Dxt5 => w.div_ceil(4) * h.div_ceil(4) * 16,
        }
    }
}

pub const FLAG_NO_INTERPOLATION: u32 = 1;
pub const FLAG_CLAMP_UVS: u32 = 2;
pub const FLAG_SPRITESHEET: u32 = 4;

#[derive(Debug, Clone)]
pub struct Mip {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

/// One frame of an animated texture (pixel rect in image `image`).
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub image: u32,
    pub time: f32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone)]
pub struct Tex {
    pub format: Format,
    pub flags: u32,
    /// Allocated size (power of two padded).
    pub tex_w: u32,
    pub tex_h: u32,
    /// Useful image size inside the allocation.
    pub img_w: u32,
    pub img_h: u32,
    /// images[i][mip]
    pub images: Vec<Vec<Mip>>,
    pub frames: Vec<Frame>,
    /// Some TEXB0004 textures hold an MP4 instead of pixels (not decoded).
    pub is_video: bool,
}

fn u32le(r: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn f32le(r: &mut impl Read) -> std::io::Result<f32> {
    Ok(f32::from_bits(u32le(r)?))
}

fn cstr(r: &mut impl Read) -> std::io::Result<String> {
    let mut s = Vec::new();
    let mut b = [0u8; 1];
    loop {
        r.read_exact(&mut b)?;
        if b[0] == 0 || s.len() > 32 {
            break;
        }
        s.push(b[0]);
    }
    Ok(String::from_utf8_lossy(&s).into_owned())
}

fn err(m: &str) -> std::io::Error {
    std::io::Error::other(m.to_string())
}

pub fn parse(bytes: &[u8]) -> std::io::Result<Tex> {
    let mut r = Cursor::new(bytes);
    let v = cstr(&mut r)?;
    if !v.starts_with("TEXV") {
        return Err(err("not a TEX file"));
    }
    let _i = cstr(&mut r)?;
    let format = Format::from_code(u32le(&mut r)?);
    let flags = u32le(&mut r)?;
    let tex_w = u32le(&mut r)?;
    let tex_h = u32le(&mut r)?;
    let img_w = u32le(&mut r)?;
    let img_h = u32le(&mut r)?;
    let _unk = u32le(&mut r)?;

    let container = cstr(&mut r)?; // TEXB0001..4
    let cver: u32 = container.get(4..).and_then(|s| s.parse().ok()).unwrap_or(1);
    let image_count = u32le(&mut r)?;
    let mut free_image: i32 = -1;
    let mut is_video = false;
    if cver >= 3 {
        free_image = u32le(&mut r)? as i32;
    }
    if cver >= 4 {
        is_video = u32le(&mut r)? != 0;
    }
    if image_count > 4096 {
        return Err(err("bad image count"));
    }

    let mut images = Vec::new();
    let mut tex = Tex { format, flags, tex_w, tex_h, img_w, img_h, images: vec![], frames: vec![], is_video };
    for _ in 0..image_count {
        let mip_count = u32le(&mut r)?;
        if mip_count > 32 {
            return Err(err("bad mip count"));
        }
        let mut mips = Vec::new();
        for _ in 0..mip_count {
            let w = u32le(&mut r)?;
            let h = u32le(&mut r)?;
            let (mut lz4, mut dsize) = (false, 0usize);
            if cver >= 2 {
                lz4 = u32le(&mut r)? != 0;
                dsize = u32le(&mut r)? as usize;
            }
            let n = u32le(&mut r)? as usize;
            let pos = r.position() as usize;
            let raw = bytes.get(pos..pos + n).ok_or_else(|| err("truncated mip"))?;
            r.set_position((pos + n) as u64);
            let data = if lz4 {
                lz4_flex::block::decompress(raw, dsize).map_err(|e| err(&format!("lz4: {e}")))?
            } else {
                raw.to_vec()
            };
            mips.push(Mip { w, h, data });
        }
        images.push(mips);
    }

    if is_video {
        tex.images = images;
        return Ok(tex);
    }

    // Embedded PNG/JPEG/...: decode to RGBA (only the first mip is needed).
    if free_image != -1 {
        for img in images.iter_mut() {
            if let Some(m) = img.first() {
                if let Ok(dec) = image::load_from_memory(&m.data) {
                    let rgba = dec.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    *img = vec![Mip { w, h, data: rgba.into_raw() }];
                }
            }
        }
        tex.format = Format::Rgba8;
        if let Some(m) = images.first().and_then(|i| i.first()) {
            // For FreeImage textures the "texture" is the decoded image.
            if tex.img_w == 0 || tex.img_w > m.w {
                tex.img_w = m.w;
                tex.img_h = m.h;
            }
            tex.tex_w = m.w;
            tex.tex_h = m.h;
        }
    }
    tex.images = images;

    // Sprite sheet frames.
    if flags & FLAG_SPRITESHEET != 0 {
        if let Ok(sv) = cstr(&mut r) {
            if sv.starts_with("TEXS") {
                let sver: u32 = sv.get(4..).and_then(|s| s.parse().ok()).unwrap_or(1);
                let count = u32le(&mut r).unwrap_or(0).min(10000);
                if sver >= 3 {
                    let _gw = u32le(&mut r);
                    let _gh = u32le(&mut r);
                }
                for _ in 0..count {
                    let Ok(image) = u32le(&mut r) else { break };
                    let time = f32le(&mut r).unwrap_or(0.1);
                    let x = f32le(&mut r).unwrap_or(0.0);
                    let y = f32le(&mut r).unwrap_or(0.0);
                    let w = f32le(&mut r).unwrap_or(0.0);
                    let a = f32le(&mut r).unwrap_or(0.0);
                    let b = f32le(&mut r).unwrap_or(0.0);
                    let h = f32le(&mut r).unwrap_or(0.0);
                    // TEXS0001: x,y,w,unk,unk,h ; TEXS0002+: x,y,w,wy,hx,h
                    let _ = (a, b);
                    tex.frames.push(Frame { image, time, x, y, w, h });
                }
            }
        }
    }
    Ok(tex)
}

// ------------------------------------------------------------------ BCn decode

fn rgb565(c: u16) -> [u8; 3] {
    let r = ((c >> 11) & 31) as u32;
    let g = ((c >> 5) & 63) as u32;
    let b = (c & 31) as u32;
    [((r * 527 + 23) >> 6) as u8, ((g * 259 + 33) >> 6) as u8, ((b * 527 + 23) >> 6) as u8]
}

fn color_block(b: &[u8], out: &mut [[u8; 4]; 16], dxt1: bool) {
    let c0 = u16::from_le_bytes([b[0], b[1]]);
    let c1 = u16::from_le_bytes([b[2], b[3]]);
    let (a, bb) = (rgb565(c0), rgb565(c1));
    let mut pal = [[0u8; 4]; 4];
    pal[0] = [a[0], a[1], a[2], 255];
    pal[1] = [bb[0], bb[1], bb[2], 255];
    if c0 > c1 || !dxt1 {
        for k in 0..3 {
            pal[2][k] = ((2 * a[k] as u32 + bb[k] as u32) / 3) as u8;
            pal[3][k] = ((a[k] as u32 + 2 * bb[k] as u32) / 3) as u8;
        }
        pal[2][3] = 255;
        pal[3][3] = 255;
    } else {
        for k in 0..3 {
            pal[2][k] = ((a[k] as u32 + bb[k] as u32) / 2) as u8;
        }
        pal[2][3] = 255;
        pal[3] = [0, 0, 0, 0];
    }
    let bits = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    for (i, px) in out.iter_mut().enumerate() {
        *px = pal[((bits >> (2 * i)) & 3) as usize];
    }
}

/// Decode DXT1/3/5 data into RGBA8.
pub fn decode_bc(format: Format, w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![0u8; w * h * 4];
    let bs = if format == Format::Dxt1 { 8 } else { 16 };
    let bw = w.div_ceil(4);
    let bh = h.div_ceil(4);
    let mut px = [[0u8; 4]; 16];
    for by in 0..bh {
        for bx in 0..bw {
            let off = (by * bw + bx) * bs;
            let Some(blk) = data.get(off..off + bs) else { continue };
            match format {
                Format::Dxt1 => color_block(blk, &mut px, true),
                Format::Dxt3 => {
                    color_block(&blk[8..], &mut px, false);
                    for (i, p) in px.iter_mut().enumerate() {
                        let a = (blk[i / 2] >> ((i % 2) * 4)) & 15;
                        p[3] = a * 17;
                    }
                }
                _ => {
                    color_block(&blk[8..], &mut px, false);
                    let (a0, a1) = (blk[0] as u32, blk[1] as u32);
                    let mut pal = [0u32; 8];
                    pal[0] = a0;
                    pal[1] = a1;
                    if a0 > a1 {
                        for k in 1..7 {
                            pal[k + 1] = ((7 - k as u32) * a0 + k as u32 * a1) / 7;
                        }
                    } else {
                        for k in 1..5 {
                            pal[k + 1] = ((5 - k as u32) * a0 + k as u32 * a1) / 5;
                        }
                        pal[6] = 0;
                        pal[7] = 255;
                    }
                    let mut bits: u64 = 0;
                    for k in 0..6 {
                        bits |= (blk[2 + k] as u64) << (8 * k);
                    }
                    for (i, p) in px.iter_mut().enumerate() {
                        p[3] = pal[((bits >> (3 * i)) & 7) as usize] as u8;
                    }
                }
            }
            for (i, p) in px.iter().enumerate() {
                let x = bx * 4 + i % 4;
                let y = by * 4 + i / 4;
                if x < w && y < h {
                    let o = (y * w + x) * 4;
                    out[o..o + 4].copy_from_slice(p);
                }
            }
        }
    }
    out
}

/// Decode any format to RGBA8 (for CPU-side resizing / previews).
pub fn to_rgba(format: Format, w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    match format {
        Format::Rgba8 => data.to_vec(),
        Format::Rg8 => data.chunks_exact(2).flat_map(|c| [c[0], c[1], 0, 255]).collect(),
        Format::R8 => data.iter().flat_map(|&c| [c, c, c, 255]).collect(),
        f => decode_bc(f, w, h, data),
    }
}
