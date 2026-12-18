// Headless test renderer (Linux, Mesa EGL):
//   cargo run --example render -- <wallpaper dir> <out.png> [width height seconds]
use glow::HasContext;
use khronos_egl as egl;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let path = std::path::PathBuf::from(&a[1]);
    let out = a[2].clone();
    let w: u32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1280);
    let h: u32 = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(720);
    let secs: f64 = a.get(5).and_then(|s| s.parse().ok()).unwrap_or(3.0);
    unsafe { std::env::set_var("EGL_PLATFORM", "surfaceless") };
    let e = unsafe { egl::DynamicInstance::<egl::EGL1_5>::load_required().unwrap() };
    let d = unsafe { e.get_platform_display(0x31DD, egl::DEFAULT_DISPLAY, &[egl::ATTRIB_NONE]) }.unwrap();
    e.initialize(d).unwrap();
    e.bind_api(egl::OPENGL_API).unwrap();
    let cfg = e.choose_first_config(d, &[egl::SURFACE_TYPE, egl::PBUFFER_BIT, egl::RENDERABLE_TYPE, egl::OPENGL_BIT, egl::NONE]).unwrap().unwrap();
    let ctx = e.create_context(d, cfg, None, &[0x3098, 3, 0x30FB, 3, 0x30FD, 1, egl::NONE]).unwrap();
    e.make_current(d, None, None, Some(ctx)).unwrap();
    let gl = unsafe { glow::Context::from_loader_function(|s| e.get_proc_address(s).map_or(std::ptr::null(), |p| p as *const _)) };
    println!("GL: {}", unsafe { gl.get_parameter_string(glow::VERSION) });

    let fbo = lwx_scene::gpu::Target::new(&gl, w, h);
    let t0 = std::time::Instant::now();
    let opts = lwx_scene::Options {
        width: w, height: h, quality: lwx_scene::Quality::Screen, user: Default::default(),
        fonts_dir: Some("/usr/share/fonts".into()), storage: None,
        compress_textures: std::env::var_os("LWX_NO_BC").is_none(), cache_dir: Some("/tmp/lwx-cache".into()),
    };
    let mut r = lwx_scene::SceneRenderer::load(&gl, &path, opts).unwrap();
    println!("loaded in {:?}, VRAM {:.1} MB", t0.elapsed(), lwx_scene::gpu::vram_used() as f64 / 1e6);
    for wmsg in &r.warnings { println!("warning: {wmsg}"); }
    let mut inp = lwx_scene::Inputs::default();
    let frames = (secs * 30.0) as usize;
    let t1 = std::time::Instant::now();
    for f in 0..frames.max(1) {
        inp.time = f as f64 / 30.0;
        inp.mouse = [0.5 + 0.3 * (inp.time as f32).sin(), 0.5];
        for k in 0..128 { inp.audio[k] = ((inp.time as f32 * 4.0 + k as f32 * 0.3).sin() * 0.5 + 0.5) * (1.0 - (k % 64) as f32 / 64.0); }
        r.render(&gl, &inp, Some(fbo.fbo));
    }
    unsafe { gl.finish() };
    if std::env::var_os("LWX_VERBOSE").is_some() { for l in r.describe() { println!("  {l}"); } }
    for (k, b) in r.vram_report().iter().take(8) { println!("    vram {:>7.2} MB  {k}", *b as f64 / 1e6); }
    println!("{} frames in {:?} ({:.1} ms/frame, software GL), VRAM {:.1} MB", frames, t1.elapsed(), t1.elapsed().as_secs_f64() * 1000.0 / frames.max(1) as f64, lwx_scene::gpu::vram_used() as f64 / 1e6);
    let mut px = vec![0u8; (w * h * 4) as usize];
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo.fbo));
        gl.read_pixels(0, 0, w as i32, h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
    }
    // GL rows are bottom-up.
    let mut img = image::RgbaImage::from_raw(w, h, px).unwrap();
    image::imageops::flip_vertical_in_place(&mut img);
    img.save(&out).unwrap();
    println!("saved {out}");
}
