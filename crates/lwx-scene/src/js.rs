//! SceneScript host on QuickJS. Scripts are wrapped into plain functions (no
//! module system needed) and talk to the scene through JSON messages.

use crate::gpu::Gl;
use crate::render::{Inputs, Kind, SceneRenderer};
use crate::util;
use rquickjs::{Context, Function, Runtime};
use serde_json::{Value, json};
use std::collections::HashSet;

const PRELUDE: &str = include_str!("js_prelude.js");
const SCRIPT_PROPS: &[&str] = &["text", "origin", "scale", "angles", "alpha", "visible", "color", "size"];
const KNOWN_EXPORTS: &[&str] = &[
    "update", "init", "destroy", "applyUserProperties", "cursorClick", "cursorDown", "cursorUp", "cursorMove", "cursorEnter", "cursorLeave",
    "mediaPlaybackChanged", "mediaPropertiesChanged", "mediaThumbnailChanged", "mediaTimelineChanged", "mediaStatusChanged", "scriptProperties",
];

pub struct Js {
    _rt: Runtime,
    ctx: Context,
    media: bool,
    audio: bool,
    media_rev: u64,
    hover: HashSet<i64>,
    was_down: bool,
    last_mouse: [f32; 2],
    script_layers: Vec<i64>,
    storage: Option<std::path::PathBuf>,
}

/// Turn an ES module SceneScript into a factory function expression.
pub fn wrap_script(src: &str) -> String {
    let re_import_all = regex::Regex::new(r#"import\s+\*\s+as\s+(\w+)\s+from\s+['"]([\w/.-]+)['"]\s*;?"#).unwrap();
    let re_import_named = regex::Regex::new(r#"import\s*\{([^}]*)\}\s*from\s+['"]([\w/.-]+)['"]\s*;?"#).unwrap();
    let re_export_list = regex::Regex::new(r"export\s*\{[^}]*\}\s*;?").unwrap();
    let re_export_default = regex::Regex::new(r"export\s+default\s+").unwrap();
    let re_export = regex::Regex::new(r"export\s+(async\s+function|function|var|let|const|class)\s+([A-Za-z_$][\w$]*)").unwrap();
    let mut s = re_import_all.replace_all(src, "const $1 = globalThis.$2;").into_owned();
    s = re_import_named
        .replace_all(&s, |c: &regex::Captures| {
            let names = c[1].replace(" as ", ": ");
            format!("const {{{names}}} = globalThis.{};", &c[2])
        })
        .into_owned();
    let mut exports: Vec<String> = KNOWN_EXPORTS.iter().map(|s| s.to_string()).collect();
    for c in re_export.captures_iter(&s) {
        let n = c[2].to_string();
        if !exports.contains(&n) {
            exports.push(n);
        }
    }
    s = re_export.replace_all(&s, "$1 $2").into_owned();
    s = re_export_list.replace_all(&s, "").into_owned();
    s = re_export_default.replace_all(&s, "var __default = ").into_owned();
    let ret: Vec<String> = exports.iter().map(|n| format!("{n}: typeof {n} !== 'undefined' ? {n} : undefined")).collect();
    format!("(function (thisLayer, thisObject, createScriptProperties) {{\n{s}\n;return {{ {} }};\n}})", ret.join(", "))
}

fn arr3(v: [f32; 3]) -> Value {
    json!([v[0], v[1], v[2]])
}

impl Js {
    pub fn new(r: &mut SceneRenderer) -> Option<Js> {
        // Find scripts on object properties.
        let mut found: Vec<(i64, String, String, Value)> = vec![];
        let mut effect_scripts = 0;
        for o in &r.objects {
            for p in SCRIPT_PROPS {
                if let Some(Value::Object(m)) = o.json.get(*p) {
                    if let Some(src) = m.get("script").and_then(|s| s.as_str()) {
                        let props = m.get("scriptproperties").cloned().unwrap_or(Value::Null);
                        found.push((o.id, p.to_string(), src.to_string(), props));
                    }
                }
            }
            if o.json.get("effects").map(|e| e.to_string().contains("\"script\"")).unwrap_or(false) {
                effect_scripts += 1;
            }
        }
        if effect_scripts > 0 {
            r.warn(format!("{effect_scripts} effect value script(s) are not supported yet"));
        }
        if found.is_empty() {
            return None;
        }

        let rt = Runtime::new().ok()?;
        rt.set_memory_limit(64 * 1024 * 1024);
        rt.set_max_stack_size(1024 * 1024);
        let ctx = Context::full(&rt).ok()?;
        let user = r.opts.user.clone();

        let layers: Vec<Value> = r
            .objects
            .iter()
            .map(|o| {
                let text = match &o.kind {
                    Kind::Text(t) => Value::String(t.text.clone()),
                    _ => Value::Null,
                };
                let frames = match &o.kind {
                    Kind::Image { tex, .. } => tex.frames.len(),
                    _ => 0,
                };
                let effects: Vec<Value> = o
                    .effects
                    .iter()
                    .map(|e| json!({"name": e.name.rsplit('/').nth(1).unwrap_or(&e.name), "file": e.name, "visible": e.visible}))
                    .collect();
                let mut init = serde_json::Map::new();
                for k in ["origin", "scale", "angles", "alpha", "color", "visible", "size", "name"] {
                    if let Some(v) = o.json.get(k) {
                        init.insert(k.to_string(), util::resolve(v, &user));
                    }
                }
                json!({
                    "id": o.id, "name": o.name, "parent": o.parent,
                    "origin": arr3(o.origin), "scale": arr3(o.scale), "angles": arr3(o.angles), "color": arr3(o.color),
                    "size": [o.size[0], o.size[1]], "alpha": o.alpha, "visible": o.visible, "text": text,
                    "effects": effects, "frames": frames, "init": init,
                    "kind": match o.kind { Kind::Image{..} => "image", Kind::Text(_) => "text", Kind::Particles(_) => "particle", Kind::Sound(_) => "sound", Kind::Compose => "compose", Kind::Empty => "other" },
                })
            })
            .collect();
        let user_vals: serde_json::Map<String, Value> =
            user.iter().map(|(k, v)| (k.clone(), v.get("value").cloned().unwrap_or_else(|| v.clone()))).collect();
        let storage = r.opts.storage.clone();
        let saved: Value = storage.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({}));
        let init = json!({"layers": layers, "user": user_vals, "storage": saved});

        let mut ok = 0;
        let script_layers: Vec<i64> = found.iter().map(|f| f.0).collect();
        let result = ctx.with(|ctx| -> rquickjs::Result<()> {
            let log = Function::new(ctx.clone(), |s: String| {
                if std::env::var_os("LWX_JS_LOG").is_some() {
                    eprintln!("[js] {s}");
                }
            })?;
            ctx.globals().set("__lwx_log", log)?;
            ctx.eval::<(), _>(PRELUDE)?;
            let f: Function = ctx.globals().get("__lwx_init")?;
            f.call::<_, ()>((init.to_string(),))?;
            let add: Function = ctx.globals().get("__lwx_add")?;
            for (id, prop, src, props) in &found {
                let wrapped = wrap_script(src);
                match ctx.eval::<Function, _>(wrapped) {
                    Ok(factory) => {
                        let over: Value = match props {
                            Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), util::resolve(v, &user))).collect()),
                            _ => json!({}),
                        };
                        if add.call::<_, ()>((*id, prop.clone(), factory, over.to_string())).is_ok() {
                            ok += 1;
                        }
                    }
                    Err(e) => {
                        let msg = ctx.catch();
                        eprintln!("[js] compile error on layer {id}.{prop}: {e} {msg:?}");
                    }
                }
            }
            Ok(())
        });
        if let Err(e) = result {
            r.warn(format!("script engine: {e}"));
            return None;
        }
        if ok < found.len() {
            r.warn(format!("{} of {} scripts failed to load", found.len() - ok, found.len()));
        }
        Some(Js { _rt: rt, ctx, media: false, audio: false, media_rev: u64::MAX, hover: HashSet::new(), was_down: false, last_mouse: [-1.0, -1.0], script_layers, storage })
    }

    /// Cursor in scene coordinates.
    fn world(r: &SceneRenderer, m: [f32; 2]) -> [f32; 2] {
        let inv = util::invert(&r.proj);
        // Screen (top-left origin) -> NDC. Our projection maps scene-top to y=-1.
        let nx = m[0] * 2.0 - 1.0;
        let ny = m[1] * 2.0 - 1.0;
        [inv[0] * nx + inv[4] * ny + inv[12], inv[1] * nx + inv[5] * ny + inv[13]]
    }

    fn hits(&self, r: &SceneRenderer, w: [f32; 2]) -> Vec<i64> {
        let mut out = vec![];
        for (i, o) in r.objects.iter().enumerate() {
            if !self.script_layers.contains(&o.id) || !o.visible {
                continue;
            }
            let inv = util::invert(&r.model(i));
            let lx = inv[0] * w[0] + inv[4] * w[1] + inv[12];
            let ly = inv[1] * w[0] + inv[5] * w[1] + inv[13];
            if lx.abs() <= o.size[0] / 2.0 && ly.abs() <= o.size[1] / 2.0 {
                out.push(o.id);
            }
        }
        out
    }

    fn call(&self, name: &str, arg: String) -> Option<Value> {
        self.ctx.with(|ctx| {
            let f: Function = ctx.globals().get(name).ok()?;
            match f.call::<_, String>((arg,)) {
                Ok(s) => serde_json::from_str(&s).ok(),
                Err(e) => {
                    eprintln!("[js] {name}: {e} {:?}", ctx.catch());
                    None
                }
            }
        })
    }

    fn apply(&mut self, r: &mut SceneRenderer, out: Option<Value>) {
        let Some(out) = out else { return };
        if let Some(f) = out.get("flags") {
            self.media = f.get("media").and_then(|v| v.as_bool()).unwrap_or(false);
            self.audio = f.get("audio").and_then(|v| v.as_bool()).unwrap_or(false);
        }
        if let (Some(st), Some(path)) = (out.get("storage"), &self.storage) {
            let _ = std::fs::write(path, st.to_string());
        }
        let Some(list) = out.get("layers").and_then(|l| l.as_array()) else { return };
        for ch in list {
            let id = ch.get("id").and_then(|i| i.as_i64()).unwrap_or(-1);
            let Some(o) = r.objects.iter_mut().find(|o| o.id == id) else { continue };
            let Some(p) = ch.get("p").and_then(|p| p.as_object()) else { continue };
            let v3 = |v: &Value| -> Option<[f32; 3]> {
                let f = util::floats(v);
                (f.len() >= 2).then(|| [f[0], f[1], *f.get(2).unwrap_or(&0.0)])
            };
            for (k, v) in p {
                match k.as_str() {
                    "origin" => o.origin = v3(v).unwrap_or(o.origin),
                    "scale" => o.scale = v3(v).unwrap_or(o.scale),
                    "angles" => o.angles = v3(v).unwrap_or(o.angles),
                    "color" => o.color = v3(v).unwrap_or(o.color),
                    "size" => {
                        if let Some(s) = v3(v) {
                            o.size = [s[0], s[1]];
                        }
                    }
                    "alpha" => o.alpha = v.as_f64().unwrap_or(o.alpha as f64) as f32,
                    "visible" => o.visible = v.as_bool().unwrap_or(o.visible),
                    "text" => {
                        if let Kind::Text(t) = &mut o.kind {
                            t.set_text(v.as_str().unwrap_or(""));
                        }
                    }
                    "effects" => {
                        if let Some(a) = v.as_array() {
                            for (e, vis) in o.effects.iter_mut().zip(a) {
                                e.visible = vis.as_bool().unwrap_or(e.visible);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn update(&mut self, r: &mut SceneRenderer, _gl: &Gl, inp: &Inputs, dt: f32) {
        let w = Self::world(r, inp.mouse);
        let (sw, sh) = (r.opts.width as f32, r.opts.height as f32);
        let mx = inp.mouse[0] * sw;
        let my = inp.mouse[1] * sh;

        // Media events.
        if self.media && inp.media.revision != self.media_rev {
            self.media_rev = inp.media.revision;
            let m = &inp.media;
            let state = if !m.enabled { 0 } else if m.playing { 1 } else { 2 };
            for (kind, data) in [
                ("mediaStatusChanged", json!({"enabled": m.enabled})),
                ("mediaPropertiesChanged", json!({"title": m.title, "artist": m.artist, "albumTitle": m.album, "subTitle": "", "albumArtist": m.artist, "genres": "", "contentType": "music"})),
                ("mediaPlaybackChanged", json!({"state": state})),
                ("mediaTimelineChanged", json!({"position": m.position, "duration": m.duration})),
                ("mediaThumbnailChanged", thumbnail_colors(m)),
            ] {
                let out = self.call("__lwx_event", json!({"kind": kind, "data": data}).to_string());
                self.apply(r, out);
            }
        }

        // Cursor events for layers under the mouse.
        let hits = self.hits(r, w);
        let ev = |kind: &str, hits: &[i64]| json!({"kind": kind, "hits": hits, "cx": w[0], "cy": w[1], "mx": mx, "my": my}).to_string();
        let moved = inp.mouse != self.last_mouse;
        self.last_mouse = inp.mouse;
        if moved {
            let enter: Vec<i64> = hits.iter().filter(|h| !self.hover.contains(h)).copied().collect();
            let leave: Vec<i64> = self.hover.iter().filter(|h| !hits.contains(h)).copied().collect();
            if !enter.is_empty() {
                let o = self.call("__lwx_event", ev("cursorEnter", &enter));
                self.apply(r, o);
            }
            if !leave.is_empty() {
                let o = self.call("__lwx_event", ev("cursorLeave", &leave));
                self.apply(r, o);
            }
            if !hits.is_empty() {
                let o = self.call("__lwx_event", ev("cursorMove", &hits));
                self.apply(r, o);
            }
            self.hover = hits.iter().copied().collect();
        }
        if inp.mouse_down != self.was_down && !hits.is_empty() {
            let o = self.call("__lwx_event", ev(if inp.mouse_down { "cursorDown" } else { "cursorUp" }, &hits));
            self.apply(r, o);
        }
        self.was_down = inp.mouse_down;
        for c in &inp.clicks {
            let cw = Self::world(r, *c);
            let ch = self.hits(r, cw);
            if !ch.is_empty() {
                let o = self.call("__lwx_event", json!({"kind": "cursorClick", "hits": ch, "cx": cw[0], "cy": cw[1], "mx": c[0] * sw, "my": c[1] * sh}).to_string());
                self.apply(r, o);
            }
        }

        let tick = json!({
            "dt": dt, "time": inp.time, "day": crate::script::day_fraction(),
            "sw": sw, "sh": sh, "cw": r.scene_w, "ch": r.scene_h,
            "cx": w[0], "cy": w[1], "mx": mx, "my": my, "down": inp.mouse_down,
            "audio": if self.audio { Some(inp.audio.to_vec()) } else { None },
        });
        let out = self.call("__lwx_tick", tick.to_string());
        self.apply(r, out);
    }
}

/// Colors WE derives from the album art: average + darker/lighter variants.
fn thumbnail_colors(m: &crate::script::Media) -> Value {
    let mut avg = [0.3f32, 0.3, 0.35];
    if let Some(img) = m.thumbnail.as_ref().and_then(|b| image::load_from_memory(b).ok()) {
        let small = img.thumbnail(16, 16).to_rgb8();
        let n = (small.width() * small.height()).max(1) as f32;
        let mut s = [0f32; 3];
        for p in small.pixels() {
            for k in 0..3 {
                s[k] += p[k] as f32 / 255.0;
            }
        }
        avg = [s[0] / n, s[1] / n, s[2] / n];
    }
    let l = avg[0] * 0.3 + avg[1] * 0.59 + avg[2] * 0.11;
    let text = if l > 0.5 { [0.0, 0.0, 0.0] } else { [1.0, 1.0, 1.0] };
    json!({
        "primaryColor": avg,
        "secondaryColor": [avg[0] * 0.6, avg[1] * 0.6, avg[2] * 0.6],
        "tertiaryColor": [(avg[0] * 1.3).min(1.0), (avg[1] * 1.3).min(1.0), (avg[2] * 1.3).min(1.0)],
        "textColor": text,
        "highContrastColor": text,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn wraps_modules() {
        let w = super::wrap_script("'use strict';\nimport * as WEMath from 'WEMath';\nexport var scriptProperties = 1;\nexport function update(v) { return v; }\nexport { a };");
        assert!(w.contains("const WEMath = globalThis.WEMath;"));
        assert!(w.contains("function update(v)"));
        assert!(!w.contains("export"));
        assert!(w.contains("scriptProperties: typeof scriptProperties"));
    }
}
