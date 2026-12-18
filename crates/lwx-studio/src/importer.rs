//! Getting wallpapers into the library: watching folders for new items,
//! extracting dropped/pasted .zip files and copying dragged folders.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// Cheap fingerprint of a folder's top level (names, sizes, modified times).
fn signature(dirs: &[PathBuf]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for d in dirs {
        d.hash(&mut h);
        if let Ok(rd) = std::fs::read_dir(d) {
            let mut items: Vec<(String, u64, u64)> = rd
                .flatten()
                .map(|e| {
                    let m = e.metadata().ok();
                    let t = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                    (e.file_name().to_string_lossy().to_string(), m.map(|m| m.len()).unwrap_or(0), t)
                })
                .collect();
            items.sort();
            items.hash(&mut h);
        }
    }
    h.finish()
}

pub enum Event {
    /// Something changed: rescan the library.
    Changed,
    /// A message for the status bar.
    Info(String),
    Error(String),
}

/// Watches library folders while Studio is open.
pub struct Watcher {
    sig: u64,
    last: Instant,
    busy: HashSet<PathBuf>,
    tx: Sender<Event>,
    pub rx: Receiver<Event>,
    pending_zip_sizes: std::collections::HashMap<PathBuf, u64>,
}

impl Watcher {
    pub fn new() -> Watcher {
        let (tx, rx) = channel();
        Watcher { sig: 0, last: Instant::now(), busy: HashSet::new(), tx, rx, pending_zip_sizes: Default::default() }
    }

    /// Call every frame; does real work every 2 seconds.
    pub fn poll(&mut self, folders: &[PathBuf], ctx: &eframe::egui::Context) {
        if self.last.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last = Instant::now();
        let mut dirs: Vec<PathBuf> = folders.to_vec();
        dirs.push(lwx_common::paths::wallpapers_dir());
        let sig = signature(&dirs);
        if self.sig == 0 {
            self.sig = sig;
        } else if sig != self.sig {
            self.sig = sig;
            let _ = self.tx.send(Event::Changed);
            ctx.request_repaint();
        }
        // New .zip files at the top of a library folder get extracted next to them.
        for d in &dirs {
            let Ok(rd) = std::fs::read_dir(d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip")) || self.busy.contains(&p) {
                    continue;
                }
                let target = p.with_extension("");
                if target.exists() {
                    continue;
                }
                // Wait until the file stops growing (still downloading/copying).
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                if self.pending_zip_sizes.get(&p) != Some(&size) {
                    self.pending_zip_sizes.insert(p.clone(), size);
                    continue;
                }
                self.busy.insert(p.clone());
                let tx = self.tx.clone();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    match extract_zip(&p, &target) {
                        Ok(n) => {
                            let _ = tx.send(Event::Info(format!("Extracted {} ({n} files)", p.file_name().unwrap_or_default().to_string_lossy())));
                        }
                        Err(e) => {
                            let _ = std::fs::remove_dir_all(&target);
                            let _ = tx.send(Event::Error(format!("Couldn't extract {}: {e}", p.display())));
                        }
                    }
                    let _ = tx.send(Event::Changed);
                    ctx.request_repaint();
                });
            }
        }
    }

    /// Import dropped files/folders into the Wallpapers folder (in the background).
    pub fn import(&self, paths: Vec<PathBuf>, ctx: &eframe::egui::Context) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let dest = lwx_common::paths::wallpapers_dir();
            let _ = std::fs::create_dir_all(&dest);
            let mut ok = 0;
            for p in paths {
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let res = if p.is_dir() {
                    copy_dir(&p, &unique(&dest.join(&name)))
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip")) {
                    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("wallpaper".into());
                    extract_zip(&p, &unique(&dest.join(stem))).map(|_| ())
                } else if lwx_common::library::kind_of_file(&p).is_some() {
                    std::fs::copy(&p, unique(&dest.join(&name))).map(|_| ()).map_err(|e| e.to_string())
                } else {
                    Err("not a wallpaper (folder, .zip, video or image)".into())
                };
                match res {
                    Ok(()) => ok += 1,
                    Err(e) => {
                        let _ = tx.send(Event::Error(format!("{name}: {e}")));
                    }
                }
            }
            if ok > 0 {
                let _ = tx.send(Event::Info(format!("Added {ok} item(s) to your Wallpapers folder")));
            }
            let _ = tx.send(Event::Changed);
            ctx.request_repaint();
        });
    }
}

fn unique(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for i in 2.. {
        let c = p.with_file_name(format!("{stem} ({i}){ext}"));
        if !c.exists() {
            return c;
        }
    }
    unreachable!()
}

pub fn copy_dir(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let p = e.path();
        let to = dst.join(e.file_name());
        if p.is_dir() {
            copy_dir(&p, &to)?;
        } else {
            std::fs::copy(&p, &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Extract a zip safely (no paths outside the target). If everything is inside
/// one top folder, that folder's contents go straight into `target`.
pub fn extract_zip(zip_path: &Path, target: &Path) -> Result<usize, String> {
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    let names: Vec<PathBuf> = (0..z.len()).filter_map(|i| z.by_index(i).ok().and_then(|e| e.enclosed_name())).collect();
    let first: HashSet<String> = names.iter().filter_map(|n| n.components().next()).map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    let strip = if first.len() == 1 && names.iter().all(|n| n.components().count() > 1) { first.into_iter().next() } else { None };
    std::fs::create_dir_all(target).map_err(|e| e.to_string())?;
    let mut n = 0;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(name) = e.enclosed_name() else { continue };
        let rel = match &strip {
            Some(s) => name.strip_prefix(s).map(|p| p.to_path_buf()).unwrap_or(name),
            None => name,
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = target.join(&rel);
        if e.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(d) = out.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let mut w = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut e, &mut w).map_err(|e| e.to_string())?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn zip_extract_strips_single_folder() {
        let dir = std::env::temp_dir().join(format!("lwx-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zp = dir.join("w.zip");
        {
            let f = std::fs::File::create(&zp).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("123/project.json", o).unwrap();
            z.write_all(b"{}").unwrap();
            z.start_file("123/scene.pkg", o).unwrap();
            z.write_all(b"x").unwrap();
            z.finish().unwrap();
        }
        let n = extract_zip(&zp, &dir.join("w")).unwrap();
        assert_eq!(n, 2);
        assert!(dir.join("w").join("project.json").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
