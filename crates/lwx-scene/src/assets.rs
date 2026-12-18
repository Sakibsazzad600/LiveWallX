//! Reading files of a Wallpaper Engine scene: from `scene.pkg` (PKGV00xx
//! archive) or from loose files in the wallpaper folder.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Index of a `scene.pkg` archive. File data is read on demand, so a 150 MB
/// package doesn't sit in RAM.
pub struct Pkg {
    path: PathBuf,
    pub version: String,
    data_start: u64,
    entries: HashMap<String, (u64, u64)>,
}

fn read_u32(r: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_str(r: &mut impl Read) -> std::io::Result<String> {
    let n = read_u32(r)? as usize;
    if n > 4096 {
        return Err(std::io::Error::other("bad pkg string"));
    }
    let mut b = vec![0u8; n];
    r.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

impl Pkg {
    pub fn open(path: &Path) -> std::io::Result<Pkg> {
        let mut f = std::io::BufReader::new(File::open(path)?);
        let version = read_str(&mut f)?;
        if !version.starts_with("PKGV") {
            return Err(std::io::Error::other("not a Wallpaper Engine package"));
        }
        let count = read_u32(&mut f)?;
        if count > 1_000_000 {
            return Err(std::io::Error::other("bad pkg header"));
        }
        let mut entries = HashMap::new();
        for _ in 0..count {
            let name = read_str(&mut f)?.replace('\\', "/");
            let off = read_u32(&mut f)? as u64;
            let size = read_u32(&mut f)? as u64;
            entries.insert(name, (off, size));
        }
        let data_start = f.stream_position()?;
        Ok(Pkg { path: path.to_path_buf(), version, data_start, entries })
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let &(off, size) = self.entries.get(name)?;
        let mut f = File::open(&self.path).ok()?;
        f.seek(SeekFrom::Start(self.data_start + off)).ok()?;
        let mut buf = vec![0u8; size as usize];
        f.read_exact(&mut buf).ok()?;
        Some(buf)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.entries.keys()
    }

    pub fn size_of(&self, name: &str) -> Option<u64> {
        self.entries.get(name).map(|e| e.1)
    }
}

/// All files a scene can use: the package first, then loose files next to it.
pub struct Assets {
    pub dir: PathBuf,
    pub pkg: Option<Pkg>,
}

impl Assets {
    /// `path` may be the wallpaper folder, its `project.json`, or the `scene.pkg`.
    pub fn open(path: &Path) -> std::io::Result<Assets> {
        let dir = if path.is_dir() { path.to_path_buf() } else { path.parent().unwrap_or(Path::new(".")).to_path_buf() };
        let pkg_path = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pkg")) {
            path.to_path_buf()
        } else {
            dir.join("scene.pkg")
        };
        let pkg = if pkg_path.is_file() { Some(Pkg::open(&pkg_path)?) } else { None };
        if pkg.is_none() && !dir.join("scene.json").is_file() {
            return Err(std::io::Error::other("no scene.pkg or scene.json"));
        }
        Ok(Assets { dir, pkg })
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let name = name.trim_start_matches('/').replace('\\', "/");
        if let Some(p) = &self.pkg {
            if let Some(d) = p.read(&name) {
                return Some(d);
            }
        }
        // Loose file (never outside the wallpaper folder).
        if name.split('/').any(|s| s == ".." || s.contains(':')) {
            return None;
        }
        std::fs::read(self.dir.join(&name)).ok()
    }

    pub fn read_string(&self, name: &str) -> Option<String> {
        self.read(name).map(|b| {
            let s = String::from_utf8_lossy(&b).into_owned();
            s.trim_start_matches('\u{feff}').to_string()
        })
    }

    pub fn json(&self, name: &str) -> Option<serde_json::Value> {
        serde_json::from_str(&self.read_string(name)?).ok()
    }

    pub fn exists(&self, name: &str) -> bool {
        self.pkg.as_ref().is_some_and(|p| p.contains(name)) || self.dir.join(name).is_file()
    }
}
