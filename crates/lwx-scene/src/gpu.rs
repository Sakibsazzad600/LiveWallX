//! OpenGL helpers: textures, render targets, shader programs, built-in textures.
//! Convention: every texture and render target stores row 0 = TOP of the image,
//! so UV (0,0) is the top-left corner everywhere (like Wallpaper Engine / D3D).

use crate::tex::{self, Format, Tex};
use crate::util::Rng;
use glow::HasContext;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

pub type Gl = glow::Context;

// GPU memory accounting (bytes), so we can report and keep VRAM low.
thread_local! {
    pub static VRAM: Cell<usize> = const { Cell::new(0) };
}

fn vram_add(n: isize) {
    VRAM.with(|v| v.set((v.get() as isize + n).max(0) as usize));
}

pub fn vram_used() -> usize {
    VRAM.with(|v| v.get())
}

pub struct Texture {
    pub id: glow::Texture,
    /// Allocated size.
    pub w: u32,
    pub h: u32,
    /// Useful image size inside (may be smaller than w/h for padded textures).
    pub img_w: u32,
    pub img_h: u32,
    pub frames: Vec<tex::Frame>,
    /// Scale applied when we shrank the texture (frame rects are in original pixels).
    pub shrink: f32,
    pub bytes: usize,
    gl: *const Gl,
}

impl Texture {
    /// `g_TextureNResolution`: allocated w,h + image w,h.
    pub fn resolution(&self) -> [f32; 4] {
        [self.w as f32, self.h as f32, self.img_w as f32, self.img_h as f32]
    }
}

impl Drop for Texture {
    fn drop(&mut self) {
        unsafe {
            (*self.gl).delete_texture(self.id);
        }
        vram_add(-(self.bytes as isize));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    /// Keep original resolution.
    Full,
    /// Never larger than the screen (default).
    Screen,
    /// Half of the screen (weak GPUs).
    Low,
}

pub struct UploadOpts {
    pub max_w: u32,
    pub max_h: u32,
    pub mipmaps: bool,
    pub s3tc: bool,
    /// Compress big RGBA images to BC1/BC3 (4-8x less VRAM).
    pub compress: bool,
    /// Where compressed results are cached (folder, key).
    pub cache: Option<(std::path::PathBuf, String)>,
}

/// BC1 (no alpha) or BC3 compression, done in parallel strips; cached on disk.
fn compress_bc(rgba: &[u8], w: u32, h: u32, cache: &Option<(std::path::PathBuf, String)>) -> (u32, Vec<u8>) {
    let opaque = rgba.chunks_exact(4).all(|p| p[3] == 255);
    let (fmt, gl_fmt) = if opaque { (texpresso::Format::Bc1, 0x83F1u32) } else { (texpresso::Format::Bc3, 0x83F3u32) };
    let size = fmt.compressed_size(w as usize, h as usize);
    let file = cache.as_ref().map(|(dir, key)| dir.join(format!("{key}-{w}x{h}-{gl_fmt:x}.bc")));
    if let Some(f) = &file {
        if let Ok(b) = std::fs::read(f) {
            if b.len() == size {
                return (gl_fmt, b);
            }
        }
    }
    let mut out = vec![0u8; size];
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 8);
    let rows_per = (h as usize).div_ceil(4).div_ceil(threads) * 4;
    let row_bytes = w as usize * 4;
    let block_row = fmt.compressed_size(w as usize, 4);
    std::thread::scope(|sc| {
        let mut rest: &mut [u8] = &mut out;
        let mut y = 0usize;
        while y < h as usize {
            let rh = rows_per.min(h as usize - y);
            let blocks = rh.div_ceil(4) * block_row;
            let (chunk, tail) = rest.split_at_mut(blocks);
            rest = tail;
            let src = &rgba[y * row_bytes..(y + rh) * row_bytes];
            sc.spawn(move || {
                let params = texpresso::Params { algorithm: texpresso::Algorithm::RangeFit, ..Default::default() };
                fmt.compress(src, w as usize, rh, params, chunk);
            });
            y += rh;
        }
    });
    if let Some(f) = &file {
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(f, &out);
    }
    (gl_fmt, out)
}

unsafe fn set_params(gl: &Gl, flags: u32, mip: bool) {
    unsafe {
        let filter = if flags & tex::FLAG_NO_INTERPOLATION != 0 { glow::NEAREST } else { glow::LINEAR };
        let min = if mip && filter == glow::LINEAR { glow::LINEAR_MIPMAP_LINEAR } else { filter };
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, min as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, filter as i32);
        let wrap = if flags & tex::FLAG_CLAMP_UVS != 0 { glow::CLAMP_TO_EDGE } else { glow::REPEAT };
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, wrap as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, wrap as i32);
    }
}

/// Upload a decoded WE texture, shrinking it when it's bigger than needed.
pub fn upload_tex(gl: &Gl, t: &Tex, o: &UploadOpts) -> Result<Texture, String> {
    let mips = t.images.first().ok_or("texture has no image")?;
    let m0 = mips.first().ok_or("texture has no mip")?;
    let sprite = !t.frames.is_empty();
    // How much to shrink (sprite sheets keep their size so frame rects stay valid).
    let k = if sprite {
        1.0
    } else {
        (o.max_w as f32 / m0.w.max(1) as f32).min(o.max_h as f32 / m0.h.max(1) as f32).min(1.0)
    };
    unsafe {
        let id = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(id));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        let mut bytes;
        let (w, h);
        let mut use_mips = false;
        if k >= 0.999 && t.format.is_compressed() && o.s3tc {
            // Keep the GPU-compressed data as-is (4-8x less VRAM than RGBA).
            let ifmt = match t.format {
                Format::Dxt1 => 0x83F1,
                Format::Dxt3 => 0x83F2,
                _ => 0x83F3,
            };
            bytes = 0;
            for (lvl, m) in mips.iter().enumerate() {
                if lvl > 0 && !o.mipmaps {
                    break;
                }
                gl.compressed_tex_image_2d(glow::TEXTURE_2D, lvl as i32, ifmt, m.w as i32, m.h as i32, 0, m.data.len() as i32, &m.data);
                bytes += m.data.len();
            }
            use_mips = o.mipmaps && mips.len() > 1;
            if !use_mips {
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, 0);
            }
            w = m0.w;
            h = m0.h;
        } else {
            let (ifmt, fmt, data, bpp): (u32, u32, Vec<u8>, usize) = match t.format {
                Format::R8 => (glow::R8, glow::RED, m0.data.clone(), 1),
                Format::Rg8 => (glow::RG8, glow::RG, m0.data.clone(), 2),
                f => (glow::RGBA8, glow::RGBA, tex::to_rgba(f, m0.w, m0.h, &m0.data), 4),
            };
            let (dw, dh, data) = if k < 0.999 {
                let nw = ((m0.w as f32 * k).round() as u32).max(1);
                let nh = ((m0.h as f32 * k).round() as u32).max(1);
                (nw, nh, resize(&data, m0.w, m0.h, nw, nh, bpp))
            } else {
                (m0.w, m0.h, data)
            };
            if bpp == 4 && o.compress && o.s3tc && !o.mipmaps && dw * dh >= 512 * 512 && dw % 4 == 0 && dh % 4 == 0 {
                let (cf, comp) = compress_bc(&data, dw, dh, &o.cache);
                gl.compressed_tex_image_2d(glow::TEXTURE_2D, 0, cf as i32, dw as i32, dh as i32, 0, comp.len() as i32, &comp);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, 0);
                set_params(gl, t.flags, false);
                vram_add(comp.len() as isize);
                let kk = dw as f32 / m0.w.max(1) as f32;
                return Ok(Texture {
                    id,
                    w: dw,
                    h: dh,
                    img_w: ((t.img_w as f32 * kk).round() as u32).clamp(1, dw),
                    img_h: ((t.img_h as f32 * kk).round() as u32).clamp(1, dh),
                    frames: t.frames.clone(),
                    shrink: kk,
                    bytes: comp.len(),
                    gl: gl as *const Gl,
                });
            }
            gl.tex_image_2d(glow::TEXTURE_2D, 0, ifmt as i32, dw as i32, dh as i32, 0, fmt, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&data)));
            if bpp < 4 {
                // Make single-channel masks read as (r, g, 0, 1) like in Wallpaper Engine.
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_SWIZZLE_A, glow::ONE as i32);
            }
            bytes = data.len();
            if o.mipmaps {
                gl.generate_mipmap(glow::TEXTURE_2D);
                bytes = bytes * 4 / 3;
                use_mips = true;
            }
            w = dw;
            h = dh;
        }
        set_params(gl, t.flags, use_mips);
        vram_add(bytes as isize);
        let kk = w as f32 / m0.w.max(1) as f32;
        Ok(Texture {
            id,
            w,
            h,
            img_w: ((t.img_w as f32 * kk).round() as u32).clamp(1, w),
            img_h: ((t.img_h as f32 * kk).round() as u32).clamp(1, h),
            frames: t.frames.clone(),
            shrink: kk,
            bytes,
            gl: gl as *const Gl,
        })
    }
}

/// Box/bilinear downscale for 1, 2 or 4 bytes per pixel.
pub fn resize(src: &[u8], w: u32, h: u32, nw: u32, nh: u32, bpp: usize) -> Vec<u8> {
    let (w, h, nw, nh) = (w as usize, h as usize, nw as usize, nh as usize);
    let mut out = vec![0u8; nw * nh * bpp];
    let sx = w as f32 / nw as f32;
    let sy = h as f32 / nh as f32;
    for y in 0..nh {
        let y0 = (y as f32 * sy) as usize;
        let y1 = (((y + 1) as f32 * sy) as usize).clamp(y0 + 1, h);
        for x in 0..nw {
            let x0 = (x as f32 * sx) as usize;
            let x1 = (((x + 1) as f32 * sx) as usize).clamp(x0 + 1, w);
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let o = (yy * w + xx) * bpp;
                    for c in 0..bpp {
                        acc[c] += src[o + c] as u32;
                    }
                    n += 1;
                }
            }
            let o = (y * nw + x) * bpp;
            for c in 0..bpp {
                out[o + c] = (acc[c] / n.max(1)) as u8;
            }
        }
    }
    out
}

/// Upload raw RGBA pixels (text, built-ins).
pub fn upload_rgba(gl: &Gl, w: u32, h: u32, data: &[u8], flags: u32, mipmaps: bool) -> Texture {
    unsafe {
        let id = gl.create_texture().expect("texture");
        gl.bind_texture(glow::TEXTURE_2D, Some(id));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(data)));
        if mipmaps {
            gl.generate_mipmap(glow::TEXTURE_2D);
        }
        set_params(gl, flags, mipmaps);
        let bytes = (w * h * 4) as usize * if mipmaps { 4 } else { 3 } / 3;
        vram_add(bytes as isize);
        Texture { id, w, h, img_w: w, img_h: h, frames: vec![], shrink: 1.0, bytes, gl: gl as *const Gl }
    }
}

/// Offscreen render target.
pub struct Target {
    pub fbo: glow::Framebuffer,
    pub tex: Texture,
}

impl Target {
    pub fn new(gl: &Gl, w: u32, h: u32) -> Target {
        let (w, h) = (w.clamp(1, 8192), h.clamp(1, 8192));
        unsafe {
            let id = gl.create_texture().expect("texture");
            gl.bind_texture(glow::TEXTURE_2D, Some(id));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            set_params(gl, tex::FLAG_CLAMP_UVS, false);
            let fbo = gl.create_framebuffer().expect("fbo");
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(id), 0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            let bytes = (w * h * 4) as usize;
            vram_add(bytes as isize);
            Target { fbo, tex: Texture { id, w, h, img_w: w, img_h: h, frames: vec![], shrink: 1.0, bytes, gl: gl as *const Gl } }
        }
    }

    pub fn bind(&self, gl: &Gl) {
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            gl.viewport(0, 0, self.tex.w as i32, self.tex.h as i32);
        }
    }

    pub fn clear(&self, gl: &Gl, c: [f32; 4]) {
        self.bind(gl);
        unsafe {
            gl.clear_color(c[0], c[1], c[2], c[3]);
            gl.clear(glow::COLOR_BUFFER_BIT);
        }
    }

    pub fn delete(self, gl: &Gl) {
        unsafe { gl.delete_framebuffer(self.fbo) };
    }
}

/// Reuses render targets of the same size (fewer allocations, less VRAM).
#[derive(Default)]
pub struct TargetPool {
    free: Vec<Target>,
}

impl TargetPool {
    pub fn get(&mut self, gl: &Gl, w: u32, h: u32) -> Target {
        if let Some(i) = self.free.iter().position(|t| t.tex.w == w && t.tex.h == h) {
            return self.free.swap_remove(i);
        }
        Target::new(gl, w, h)
    }
    pub fn put(&mut self, t: Target) {
        self.free.push(t);
    }
    pub fn bytes(&self) -> usize {
        self.free.iter().map(|t| t.tex.bytes).sum()
    }
    pub fn clear(&mut self, gl: &Gl) {
        for t in self.free.drain(..) {
            t.delete(gl);
        }
    }
}

/// A linked shader program with cached uniform locations.
pub struct Program {
    pub id: glow::Program,
    locs: std::cell::RefCell<HashMap<String, Option<glow::UniformLocation>>>,
}

impl Program {
    pub fn new(gl: &Gl, vs: &str, fs: &str) -> Result<Program, String> {
        unsafe {
            let p = gl.create_program()?;
            let mut shaders = vec![];
            for (ty, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
                let s = gl.create_shader(ty)?;
                gl.shader_source(s, src);
                gl.compile_shader(s);
                if !gl.get_shader_compile_status(s) {
                    let log = gl.get_shader_info_log(s);
                    gl.delete_shader(s);
                    gl.delete_program(p);
                    let kind = if ty == glow::VERTEX_SHADER { "vertex" } else { "fragment" };
                    return Err(format!("{kind} shader: {}", log.lines().take(6).collect::<Vec<_>>().join(" | ")));
                }
                gl.attach_shader(p, s);
                shaders.push(s);
            }
            gl.bind_attrib_location(p, 0, "a_Position");
            gl.bind_attrib_location(p, 1, "a_TexCoord");
            gl.bind_attrib_location(p, 2, "a_Color");
            gl.link_program(p);
            for s in shaders {
                gl.detach_shader(p, s);
                gl.delete_shader(s);
            }
            if !gl.get_program_link_status(p) {
                let log = gl.get_program_info_log(p);
                gl.delete_program(p);
                return Err(format!("link: {log}"));
            }
            Ok(Program { id: p, locs: Default::default() })
        }
    }

    pub fn loc(&self, gl: &Gl, name: &str) -> Option<glow::UniformLocation> {
        if let Some(l) = self.locs.borrow().get(name) {
            return l.clone();
        }
        let l = unsafe { gl.get_uniform_location(self.id, name) };
        self.locs.borrow_mut().insert(name.to_string(), l.clone());
        l
    }

    pub fn f1(&self, gl: &Gl, name: &str, v: f32) {
        if let Some(l) = self.loc(gl, name) {
            unsafe { gl.uniform_1_f32(Some(&l), v) };
        }
    }
    pub fn fv(&self, gl: &Gl, name: &str, v: &[f32]) {
        if let Some(l) = self.loc(gl, name) {
            unsafe {
                match v.len() {
                    1 => gl.uniform_1_f32(Some(&l), v[0]),
                    2 => gl.uniform_2_f32(Some(&l), v[0], v[1]),
                    3 => gl.uniform_3_f32(Some(&l), v[0], v[1], v[2]),
                    _ => gl.uniform_4_f32(Some(&l), v[0], v[1], v[2], *v.get(3).unwrap_or(&1.0)),
                }
            }
        }
    }
    pub fn farr(&self, gl: &Gl, name: &str, v: &[f32]) {
        let l = self.loc(gl, name).or_else(|| self.loc(gl, &format!("{name}[0]")));
        if let Some(l) = l {
            unsafe { gl.uniform_1_f32_slice(Some(&l), v) };
        }
    }
    pub fn i1(&self, gl: &Gl, name: &str, v: i32) {
        if let Some(l) = self.loc(gl, name) {
            unsafe { gl.uniform_1_i32(Some(&l), v) };
        }
    }
    pub fn mat4(&self, gl: &Gl, name: &str, m: &[f32; 16]) {
        if let Some(l) = self.loc(gl, name) {
            unsafe { gl.uniform_matrix_4_f32_slice(Some(&l), false, m) };
        }
    }

    pub fn delete(&self, gl: &Gl) {
        unsafe { gl.delete_program(self.id) };
    }
}

/// Quad + dynamic vertex buffer shared by all draws.
pub struct Mesh {
    pub vao: glow::VertexArray,
    pub vbo: glow::Buffer,
}

impl Mesh {
    pub fn new(gl: &Gl) -> Mesh {
        unsafe {
            let vao = gl.create_vertex_array().unwrap();
            let vbo = gl.create_buffer().unwrap();
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            // pos(3) uv(2) color(4)
            let stride = 9 * 4;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, stride, 12);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 4, glow::FLOAT, false, stride, 20);
            Mesh { vao, vbo }
        }
    }

    /// Draw triangles from interleaved vertices (pos3 uv2 color4).
    pub fn draw(&self, gl: &Gl, verts: &[f32]) {
        unsafe {
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            let bytes = std::slice::from_raw_parts(verts.as_ptr() as *const u8, std::mem::size_of_val(verts));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
            gl.draw_arrays(glow::TRIANGLES, 0, (verts.len() / 9) as i32);
        }
    }

    /// Centered quad of w x h with UV (0,0) at top-left; `flip` puts the top at -y.
    pub fn quad(w: f32, h: f32, uv: [f32; 4], color: [f32; 4]) -> Vec<f32> {
        let (x0, x1, y0, y1) = (-w / 2.0, w / 2.0, h / 2.0, -h / 2.0);
        let (u0, v0, u1, v1) = (uv[0], uv[1], uv[2], uv[3]);
        let c = color;
        let v = |x: f32, y: f32, u: f32, vv: f32| [x, y, 0.0, u, vv, c[0], c[1], c[2], c[3]];
        [v(x0, y0, u0, v0), v(x1, y0, u1, v0), v(x1, y1, u1, v1), v(x0, y0, u0, v0), v(x1, y1, u1, v1), v(x0, y1, u0, v1)].concat()
    }
}

/// Blend states used by WE materials.
pub fn set_blend(gl: &Gl, mode: &str) {
    unsafe {
        match mode {
            "translucent" => {
                gl.enable(glow::BLEND);
                gl.blend_func_separate(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA, glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            }
            "additive" => {
                gl.enable(glow::BLEND);
                gl.blend_func_separate(glow::SRC_ALPHA, glow::ONE, glow::ZERO, glow::ONE);
            }
            "multiply" => {
                gl.enable(glow::BLEND);
                gl.blend_func(glow::DST_COLOR, glow::ZERO);
            }
            "premultiplied" => {
                gl.enable(glow::BLEND);
                gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            }
            _ => gl.disable(glow::BLEND), // "normal", "disabled": overwrite
        }
    }
}

// ---------------------------------------------------------------- built-in textures

fn smooth_noise(size: usize, seed: u64, octaves: u32) -> Vec<f32> {
    let mut rng = Rng::new(seed);
    let g = 16usize;
    let grid: Vec<f32> = (0..g * g * 16).map(|_| rng.next()).collect();
    let mut out = vec![0f32; size * size];
    for (i, o) in out.iter_mut().enumerate() {
        let (x, y) = ((i % size) as f32 / size as f32, (i / size) as f32 / size as f32);
        let mut amp = 0.5;
        let mut sum = 0.0;
        for oct in 0..octaves {
            let f = (4usize << oct).min(g * 4) as f32;
            let (fx, fy) = (x * f, y * f);
            let (ix, iy) = (fx.floor() as usize, fy.floor() as usize);
            let (tx, ty) = (fx.fract(), fy.fract());
            let n = f as usize;
            let at = |a: usize, b: usize| grid[((b % n) * n + (a % n)) % grid.len()];
            let sx = tx * tx * (3.0 - 2.0 * tx);
            let sy = ty * ty * (3.0 - 2.0 * ty);
            let a = at(ix, iy) + (at(ix + 1, iy) - at(ix, iy)) * sx;
            let b = at(ix, iy + 1) + (at(ix + 1, iy + 1) - at(ix, iy + 1)) * sx;
            sum += (a + (b - a) * sy) * amp;
            amp *= 0.5;
        }
        *o = sum / (1.0 - 0.5f32.powi(octaves as i32));
    }
    out
}

/// Textures Wallpaper Engine ships with the app (not inside wallpapers).
/// We generate look-alikes so wallpapers that use them still work.
pub fn builtin(gl: &Gl, name: &str) -> Texture {
    let n = name.to_ascii_lowercase();
    let solid = |c: [u8; 4]| upload_rgba(gl, 1, 1, &c, 0, false);
    if n.contains("normal") {
        // Normal maps in WE particles use X in alpha and Y in green.
        let drop = n.contains("drop") || n.contains("rain") || n.contains("halo") || n.contains("water");
        if !drop {
            return solid([255, 128, 0, 128]);
        }
        let size = 64usize;
        let mut data = vec![0u8; size * size * 4];
        for y in 0..size {
            for x in 0..size {
                let fx = (x as f32 + 0.5) / size as f32 * 2.0 - 1.0;
                let fy = (y as f32 + 0.5) / size as f32 * 2.0 - 1.0;
                let r2 = fx * fx + fy * fy;
                let o = (y * size + x) * 4;
                if r2 < 0.85 {
                    data[o..o + 4].copy_from_slice(&[255, ((-fy * 0.5 + 0.5) * 255.0) as u8, 0, ((fx * 0.5 + 0.5) * 255.0) as u8]);
                } else {
                    data[o..o + 4].copy_from_slice(&[255, 128, 0, 128]);
                }
            }
        }
        return upload_rgba(gl, size as u32, size as u32, &data, tex::FLAG_CLAMP_UVS, true);
    }
    match n.as_str() {
        "util/white" | "1" | "white" => return solid([255, 255, 255, 255]),
        "util/black" | "0" | "black" => return solid([0, 0, 0, 255]),
        "util/noflow" | "util/flowmap" => return solid([128, 128, 0, 255]),
        "util/transparent" => return solid([0, 0, 0, 0]),
        _ => {}
    }
    if n.starts_with("util/") {
        let size = 256usize;
        let smooth = n.contains("perlin") || n.contains("cloud");
        let mut rng = Rng::new(7);
        let ch: Vec<Vec<f32>> = if smooth {
            (0..4).map(|c| smooth_noise(size, 11 + c, 5)).collect()
        } else {
            (0..4).map(|_| (0..size * size).map(|_| rng.next()).collect()).collect()
        };
        let data: Vec<u8> = (0..size * size).flat_map(|i| [ch[0][i], ch[1][i], ch[2][i], ch[3][i]].map(|v| (v * 255.0) as u8)).collect();
        return upload_rgba(gl, size as u32, size as u32, &data, 0, true);
    }
    // Particle sprites.
    let size = 128usize;
    let mut data = vec![0u8; size * size * 4];
    let kind = if n.contains("drops_sheet") || n.contains("waterdrop") || n.contains("sharp_halo") {
        6
    } else if n.contains("rain") || n.contains("drop") || n.contains("streak") {
        1
    } else if n.contains("halo") || n.contains("ring") || n.contains("bubble") {
        2
    } else if n.contains("petal") || n.contains("rose") || n.contains("sakura") || n.contains("leaf") || n.contains("leaves") {
        3
    } else if n.contains("smoke") || n.contains("cloud") || n.contains("fog") || n.contains("mist") {
        4
    } else if n.contains("spark") || n.contains("fire") || n.contains("ember") || n.contains("flare") || n.contains("star") || n.contains("glow") {
        5
    } else {
        0
    };
    let noise = if kind == 4 { smooth_noise(size, 3, 5) } else { vec![] };
    for y in 0..size {
        for x in 0..size {
            let fx = (x as f32 + 0.5) / size as f32 * 2.0 - 1.0;
            let fy = (y as f32 + 0.5) / size as f32 * 2.0 - 1.0;
            let r = (fx * fx + fy * fy).sqrt();
            let a = match kind {
                1 => {
                    let e = (fx * 6.0).powi(2) + fy * fy;
                    (1.0 - e.sqrt()).clamp(0.0, 1.0).powf(0.7)
                }
                2 => (1.0 - ((r - 0.8).abs() * 8.0)).clamp(0.0, 1.0) + (1.0 - r).clamp(0.0, 1.0) * 0.15,
                3 => {
                    let e = (fx * 1.0).powi(2) + (fy * 1.9).powi(2);
                    ((1.0 - e) * 6.0).clamp(0.0, 1.0)
                }
                4 => ((1.0 - r).clamp(0.0, 1.0).powf(1.5) * (0.4 + noise[y * size + x] * 0.9)).clamp(0.0, 1.0),
                5 => (1.0 - r).clamp(0.0, 1.0).powf(2.5),
                6 => ((0.92 - r) * 12.0).clamp(0.0, 1.0),
                _ => (1.0 - r).clamp(0.0, 1.0).powf(1.6),
            };
            let o = (y * size + x) * 4;
            data[o..o + 4].copy_from_slice(&[255, 255, 255, (a * 255.0) as u8]);
        }
    }
    upload_rgba(gl, size as u32, size as u32, &data, tex::FLAG_CLAMP_UVS, true)
}

pub type TexRef = Rc<Texture>;
