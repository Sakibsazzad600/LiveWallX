// cargo run --example dump -- <wallpaper folder> <out dir>
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let assets = lwx_scene::assets::Assets::open(std::path::Path::new(&a[1])).unwrap();
    let out = std::path::Path::new(&a[2]);
    std::fs::create_dir_all(out).unwrap();
    let pkg = assets.pkg.as_ref().unwrap();
    let mut names: Vec<_> = pkg.names().cloned().collect();
    names.sort();
    for n in names.iter().filter(|n| n.ends_with(".tex")) {
        let b = assets.read(n).unwrap();
        match lwx_scene::tex::parse(&b) {
            Ok(t) => {
                let m = &t.images[0][0];
                println!("{n}: {:?} flags={} tex={}x{} img={}x{} mips={} imgs={} frames={} video={}", t.format, t.flags, t.tex_w, t.tex_h, t.img_w, t.img_h, t.images[0].len(), t.images.len(), t.frames.len(), t.is_video);
                if !t.is_video {
                    let rgba = lwx_scene::tex::to_rgba(t.format, m.w, m.h, &m.data);
                    let img = image::RgbaImage::from_raw(m.w, m.h, rgba).unwrap();
                    let small = image::imageops::thumbnail(&img, 256, 256);
                    small.save(out.join(format!("{}.png", n.replace('/', "_")))).unwrap();
                }
            }
            Err(e) => println!("{n}: ERROR {e}"),
        }
    }
}
