//! "Now playing" info from Windows (System Media Transport Controls), for
//! wallpapers with music widgets. Polled on a background thread only while a
//! wallpaper wants it.

use lwx_scene::Media;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;

pub struct MediaWatcher {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl MediaWatcher {
    pub fn start(out: Arc<Mutex<Media>>) -> MediaWatcher {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::Builder::new()
            .name("lwx-media".into())
            .spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                }
                let mgr = Manager::RequestAsync().and_then(|op| op.join()).ok();
                let mut last_title = String::new();
                while !s.load(Ordering::Relaxed) {
                    if let Some(m) = &mgr {
                        let _ = poll(m, &out, &mut last_title);
                    }
                    for _ in 0..10 {
                        if s.load(Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
            })
            .ok();
        MediaWatcher { stop, thread }
    }
}

impl Drop for MediaWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn poll(mgr: &Manager, out: &Arc<Mutex<Media>>, last_title: &mut String) -> windows::core::Result<()> {
    let mut m = Media::default();
    if let Ok(s) = mgr.GetCurrentSession() {
        m.enabled = true;
        if let Ok(props) = s.TryGetMediaPropertiesAsync().and_then(|op| op.join()) {
            m.title = props.Title().map(|t| t.to_string()).unwrap_or_default();
            m.artist = props.Artist().map(|t| t.to_string()).unwrap_or_default();
            m.album = props.AlbumTitle().map(|t| t.to_string()).unwrap_or_default();
            // Album art only when the song changes (it costs a stream read).
            let key = format!("{}|{}", m.title, m.artist);
            if key != *last_title {
                *last_title = key;
                if let Ok(r) = props.Thumbnail() {
                    if let Ok(stream) = r.OpenReadAsync().and_then(|op| op.join()) {
                        let size = stream.Size().unwrap_or(0).min(8 * 1024 * 1024) as u32;
                        if size > 0 {
                            if let Ok(reader) = DataReader::CreateDataReader(&stream) {
                                if reader.LoadAsync(size).and_then(|op| op.join()).is_ok() {
                                    let mut buf = vec![0u8; size as usize];
                                    if reader.ReadBytes(&mut buf).is_ok() {
                                        m.thumbnail = Some(Arc::new(buf));
                                    }
                                }
                            }
                        }
                    }
                }
            } else if let Ok(prev) = out.lock() {
                m.thumbnail = prev.thumbnail.clone();
            }
        }
        if let Ok(pb) = s.GetPlaybackInfo() {
            m.playing = pb.PlaybackStatus().map(|st| st == Status::Playing).unwrap_or(false);
        }
        if let Ok(tl) = s.GetTimelineProperties() {
            m.position = tl.Position().map(|d| d.Duration as f64 / 1e7).unwrap_or(0.0);
            m.duration = tl.EndTime().map(|d| d.Duration as f64 / 1e7).unwrap_or(0.0);
        }
    }
    if let Ok(mut o) = out.lock() {
        let changed = o.enabled != m.enabled || o.playing != m.playing || o.title != m.title || o.artist != m.artist || (o.position - m.position).abs() > 0.5;
        if changed {
            m.revision = o.revision + 1;
            *o = m;
        }
    }
    Ok(())
}
