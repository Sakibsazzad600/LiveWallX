//! Tiny file logger (`%APPDATA%\LiveWallX\engine.log`), rotated at 512 KB.

use std::io::Write;
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

pub fn write(msg: &str) {
    let _g = LOCK.lock();
    let path = lwx_common::paths::log_path();
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 512 * 1024 {
            let _ = std::fs::rename(&path, path.with_extension("old.log"));
        }
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{}] {}", super::util::local_time_string(t), msg);
    }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::win::log::write(&format!($($t)*)) };
}
