//! Quick compatibility check of a scene without a GPU (for library badges).

use crate::assets::Assets;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Everything in the scene is supported.
    Full,
    /// Plays, but some parts are missing or approximated.
    Partial,
    /// Can't be played.
    None,
}

#[derive(Debug, Clone)]
pub struct Compat {
    pub level: Level,
    pub notes: Vec<String>,
}

const KNOWN_INCLUDES: &[&str] = &[
    "common.h", "common_blending.h", "common_blur.h", "common_perspective.h", "common_fragment.h", "common_vertex.h",
    "common_composite.h", "common_particles.h", "common_pbr.h", "common_fog.h", "common_lighting.h",
];

pub fn analyze(path: &std::path::Path) -> Compat {
    let mut notes: Vec<String> = vec![];
    let mut partial = false;
    let assets = match Assets::open(path) {
        Ok(a) => a,
        Err(e) => return Compat { level: Level::None, notes: vec![format!("Can't open: {e}")] },
    };
    let Some(scene) = assets.json("scene.json") else {
        return Compat { level: Level::None, notes: vec!["scene.json is missing".into()] };
    };
    let objects = scene.get("objects").and_then(|o| o.as_array()).cloned().unwrap_or_default();
    let mut puppets = 0;
    let mut models3d = 0;
    let mut effect_scripts = 0;
    let mut approx_tex = std::collections::BTreeSet::new();
    let mut shaders = std::collections::BTreeSet::new();
    for o in &objects {
        if let Some(img) = o.get("image").and_then(|i| i.as_str()) {
            if let Some(m) = assets.json(img) {
                if m.get("puppet").is_some() {
                    puppets += 1;
                }
                if let Some(mat) = m.get("material").and_then(|x| x.as_str()).and_then(|x| assets.json(x)) {
                    collect(&mat, &assets, &mut shaders, &mut approx_tex);
                }
            }
        }
        if o.get("model").is_some() {
            models3d += 1;
        }
        if let Some(p) = o.get("particle").and_then(|p| p.as_str()).and_then(|p| assets.json(p)) {
            if let Some(mat) = p.get("material").and_then(|m| m.as_str()).and_then(|m| assets.json(m)) {
                collect(&mat, &assets, &mut shaders, &mut approx_tex);
            }
        }
        if let Some(effs) = o.get("effects").and_then(|e| e.as_array()) {
            for e in effs {
                if e.to_string().contains("\"script\"") {
                    effect_scripts += 1;
                }
                if let Some(def) = e.get("file").and_then(|f| f.as_str()).and_then(|f| assets.json(f)) {
                    for p in def.get("passes").and_then(|p| p.as_array()).cloned().unwrap_or_default() {
                        if let Some(mat) = p.get("material").and_then(|m| m.as_str()).and_then(|m| assets.json(m)) {
                            collect(&mat, &assets, &mut shaders, &mut approx_tex);
                        }
                    }
                }
            }
        }
    }
    let mut unknown_inc = std::collections::BTreeSet::new();
    for s in &shaders {
        if s.starts_with("generic") {
            continue;
        }
        for ext in ["vert", "frag"] {
            match assets.read_string(&format!("shaders/{s}.{ext}")) {
                Some(src) => {
                    for line in src.lines() {
                        if let Some(r) = line.trim().strip_prefix("#include") {
                            let n = r.trim().trim_matches(|c| c == '"' || c == '<' || c == '>');
                            if !KNOWN_INCLUDES.contains(&n) {
                                unknown_inc.insert(n.to_string());
                            }
                        }
                    }
                }
                None => {
                    partial = true;
                    notes.push(format!("Missing shader: {s}"));
                    break;
                }
            }
        }
    }
    if puppets > 0 {
        partial = true;
        notes.push(format!("{puppets} animated character layer(s) shown still (puppet animation)"));
    }
    if models3d > 0 {
        partial = true;
        notes.push(format!("{models3d} 3D model(s) not shown"));
    }
    if effect_scripts > 0 {
        partial = true;
        notes.push(format!("{effect_scripts} scripted effect value(s) ignored"));
    }
    if !unknown_inc.is_empty() {
        partial = true;
        notes.push(format!("Unknown shader headers: {}", unknown_inc.into_iter().collect::<Vec<_>>().join(", ")));
    }
    if !approx_tex.is_empty() {
        notes.push(format!("{} built-in texture(s) approximated", approx_tex.len()));
    }
    Compat { level: if partial { Level::Partial } else { Level::Full }, notes }
}

fn collect(mat: &Value, assets: &Assets, shaders: &mut std::collections::BTreeSet<String>, approx: &mut std::collections::BTreeSet<String>) {
    for p in mat.get("passes").and_then(|p| p.as_array()).cloned().unwrap_or_default() {
        if let Some(s) = p.get("shader").and_then(|s| s.as_str()) {
            shaders.insert(s.to_string());
        }
        for t in p.get("textures").and_then(|t| t.as_array()).cloned().unwrap_or_default() {
            if let Some(t) = t.as_str() {
                if !t.starts_with("util/") && !assets.exists(&format!("materials/{t}.tex")) {
                    approx.insert(t.to_string());
                }
            }
        }
    }
}
