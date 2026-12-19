//! Turns Wallpaper Engine shader sources (GLSL with HLSL-style helpers,
//! `[COMBO]` options and JSON-annotated uniforms) into GLSL 3.30 that any
//! OpenGL 3.3 driver compiles. The `common*.h` headers are our own
//! re-implementations of the helpers WE shaders use.

use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// A uniform declared by a WE shader, with its editor annotation.
#[derive(Debug, Clone)]
pub struct UniformInfo {
    pub name: String,
    pub ty: String,
    /// Key used in material/scene "constantshadervalues".
    pub material: Option<String>,
    pub default: Option<Value>,
    /// For samplers: default texture ("util/white", …) and combo to enable.
    pub tex_default: Option<String>,
    pub tex_combo: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ShaderInfo {
    /// Combos declared with `// [COMBO]` and their default values.
    pub combos: BTreeMap<String, i64>,
    pub uniforms: HashMap<String, UniformInfo>,
}

const PRELUDE: &str = r#"
#define GLSL 1
#define HLSL 0
#define M_PI 3.14159265359
#define M_PI_HALF 1.57079632679
#define M_PI_2 6.28318530718
#define SQRT_2 1.41421356237
#define SQRT_3 1.73205080757
#define CAST2(x) (vec2(x))
#define CAST3(x) (vec3(x))
#define CAST4(x) (vec4(x))
#define CAST3X3(x) (mat3(x))
#define saturate(x) (clamp(x, 0.0, 1.0))
#define texSample2D texture
#define texSample2DLod textureLod
#define mul(x, y) ((y) * (x))
#define frac fract
#define atan2 atan
#define lerp mix
#define ddx dFdx
#define ddy(x) dFdy(-(x))
#define fmod(x, y) ((x) - (y) * trunc((x) / (y)))
#define log10(x) (log2(x) * 0.301029995663981)
int lwx_mod(int a, int b) { return a % b; }
float lwx_mod(float a, float b) { return a - b * trunc(a / b); }
vec2 lwx_mod(vec2 a, float b) { return a - b * trunc(a / b); }
vec3 lwx_mod(vec3 a, float b) { return a - b * trunc(a / b); }
vec4 lwx_mod(vec4 a, float b) { return a - b * trunc(a / b); }
vec2 lwx_mod(vec2 a, vec2 b) { return a - b * trunc(a / b); }
vec3 lwx_mod(vec3 a, vec3 b) { return a - b * trunc(a / b); }
vec4 lwx_mod(vec4 a, vec4 b) { return a - b * trunc(a / b); }
"#;

pub const COMMON_H: &str = r#"
float greyscale(vec3 color) { return dot(color, vec3(0.11, 0.59, 0.3)); }
vec2 rotateVec2(vec2 v, float r) {
    vec2 cs = vec2(cos(r), sin(r));
    return vec2(v.x * cs.x - v.y * cs.y, v.x * cs.y + v.y * cs.x);
}
vec3 hsv2rgb(vec3 c) {
    vec4 K = vec4(1.0, 2.0 / 3.0, 1.0 / 3.0, 3.0);
    vec3 p = abs(fract(c.xxx + K.xyz) * 6.0 - K.www);
    return c.z * mix(K.xxx, clamp(p - K.xxx, 0.0, 1.0), c.y);
}
vec3 rgb2hsv(vec3 c) {
    vec4 K = vec4(0.0, -1.0 / 3.0, 2.0 / 3.0, -1.0);
    vec4 p = mix(vec4(c.bg, K.wz), vec4(c.gb, K.xy), step(c.b, c.g));
    vec4 q = mix(vec4(p.xyw, c.r), vec4(c.r, p.yzx), step(p.x, c.r));
    float d = q.x - min(q.w, q.y);
    float e = 1.0e-10;
    return vec3(abs(q.z + (q.w - q.y) / (6.0 * d + e)), d / (q.x + e), q.x);
}
float hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}
"#;

pub const COMMON_BLENDING_H: &str = r#"
vec3 lwx_hsv2rgb(vec3 c) {
    vec4 K = vec4(1.0, 2.0 / 3.0, 1.0 / 3.0, 3.0);
    vec3 p = abs(fract(c.xxx + K.xyz) * 6.0 - K.www);
    return c.z * mix(K.xxx, clamp(p - K.xxx, 0.0, 1.0), c.y);
}
vec3 lwx_rgb2hsv(vec3 c) {
    vec4 K = vec4(0.0, -1.0 / 3.0, 2.0 / 3.0, -1.0);
    vec4 p = mix(vec4(c.bg, K.wz), vec4(c.gb, K.xy), step(c.b, c.g));
    vec4 q = mix(vec4(p.xyw, c.r), vec4(c.r, p.yzx), step(p.x, c.r));
    float d = q.x - min(q.w, q.y);
    return vec3(abs(q.z + (q.w - q.y) / (6.0 * d + 1.0e-10)), d / (q.x + 1.0e-10), q.x);
}
vec3 lwxBlend(int mode, vec3 A, vec3 B) {
    if (mode == 1) return min(A, B);                                       // darken
    if (mode == 2) return A * B;                                           // multiply
    if (mode == 3) return 1.0 - (1.0 - A) / max(B, vec3(0.0001));          // color burn
    if (mode == 4) return max(A + B - 1.0, vec3(0.0));                     // linear burn
    if (mode == 5) return max(A, B);                                       // lighten
    if (mode == 6) return 1.0 - (1.0 - A) * (1.0 - B);                     // screen
    if (mode == 7) return A / max(1.0 - B, vec3(0.0001));                  // color dodge
    if (mode == 8) return min(A + B, vec3(1.0));                           // linear dodge (add)
    if (mode == 9) return mix(2.0 * A * B, 1.0 - 2.0 * (1.0 - A) * (1.0 - B), step(0.5, A)); // overlay
    if (mode == 10) return mix(2.0 * A * B + A * A * (1.0 - 2.0 * B), sqrt(A) * (2.0 * B - 1.0) + 2.0 * A * (1.0 - B), step(0.5, B)); // soft light
    if (mode == 11) return mix(2.0 * A * B, 1.0 - 2.0 * (1.0 - A) * (1.0 - B), step(0.5, B)); // hard light
    if (mode == 12) return mix(1.0 - (1.0 - A) / max(2.0 * B, vec3(0.0001)), A / max(2.0 * (1.0 - B), vec3(0.0001)), step(0.5, B)); // vivid light
    if (mode == 13) return clamp(A + 2.0 * B - 1.0, 0.0, 1.0);             // linear light
    if (mode == 14) return mix(min(A, 2.0 * B), max(A, 2.0 * B - 1.0), step(0.5, B)); // pin light
    if (mode == 15) return step(1.0, A + B);                               // hard mix
    if (mode == 16) return abs(A - B);                                     // difference
    if (mode == 17) return A + B - 2.0 * A * B;                            // exclusion
    if (mode == 18) return max(A - B, vec3(0.0));                          // subtract
    if (mode == 19) return min(A * A / max(1.0 - B, vec3(0.0001)), vec3(1.0)); // reflect
    if (mode == 20) return min(B * B / max(1.0 - A, vec3(0.0001)), vec3(1.0)); // glow
    if (mode == 21) return min(A, B) - max(A, B) + 1.0;                    // phoenix
    if (mode == 22) return (A + B) * 0.5;                                  // average
    if (mode == 23) return 1.0 - abs(1.0 - A - B);                         // negation
    if (mode >= 24 && mode <= 27) {
        vec3 a = lwx_rgb2hsv(A); vec3 b = lwx_rgb2hsv(B);
        if (mode == 24) return lwx_hsv2rgb(vec3(b.x, a.y, a.z));          // hue
        if (mode == 25) return lwx_hsv2rgb(vec3(a.x, b.y, a.z));          // saturation
        if (mode == 26) return lwx_hsv2rgb(vec3(b.x, b.y, a.z));          // color
        return lwx_hsv2rgb(vec3(a.x, a.y, b.z));                           // luminosity
    }
    if (mode == 28) return A + B;                                          // add (unclamped)
    return B;                                                              // normal
}
vec3 ApplyBlending(int mode, vec3 A, vec3 B, float opacity) {
    return mix(A, lwxBlend(mode, A, B), opacity);
}
vec3 ApplyBlending(float mode, vec3 A, vec3 B, float opacity) { return ApplyBlending(int(mode), A, B, opacity); }
"#;

pub const COMMON_BLUR_H: &str = r#"
uniform sampler2D g_Texture0;
vec4 blur13a(vec2 u, vec2 d) {
    vec2 o1 = 1.411764705882353 * d;
    vec2 o2 = 3.2941176470588234 * d;
    vec2 o3 = 5.176470588235294 * d;
    return texture(g_Texture0, u) * 0.1964825501511404
        + texture(g_Texture0, u + o1) * 0.2969069646728344
        + texture(g_Texture0, u - o1) * 0.2969069646728344
        + texture(g_Texture0, u + o2) * 0.09447039785044732
        + texture(g_Texture0, u - o2) * 0.09447039785044732
        + texture(g_Texture0, u + o3) * 0.010381362401148057
        + texture(g_Texture0, u - o3) * 0.010381362401148057;
}
vec4 blur7a(vec2 u, vec2 d) {
    vec2 o1 = 1.3846153846 * d;
    vec2 o2 = 3.2307692308 * d;
    return texture(g_Texture0, u) * 0.2270270270
        + texture(g_Texture0, u + o1) * 0.3162162162
        + texture(g_Texture0, u - o1) * 0.3162162162
        + texture(g_Texture0, u + o2) * 0.0702702703
        + texture(g_Texture0, u - o2) * 0.0702702703;
}
vec4 blur3a(vec2 u, vec2 d) {
    vec2 o1 = 1.3333333333 * d;
    return texture(g_Texture0, u) * 0.29411764705882354
        + texture(g_Texture0, u + o1) * 0.35294117647058826
        + texture(g_Texture0, u - o1) * 0.35294117647058826;
}
vec3 blur13(vec2 u, vec2 d) { return blur13a(u, d).rgb; }
vec3 blur7(vec2 u, vec2 d) { return blur7a(u, d).rgb; }
vec3 blur3(vec2 u, vec2 d) { return blur3a(u, d).rgb; }
"#;

pub const COMMON_PERSPECTIVE_H: &str = r#"
mat3 squareToQuad(vec2 p0, vec2 p1, vec2 p2, vec2 p3) {
    // Projective mapping of the unit square onto the quad p0..p3 (Heckbert).
    float dx1 = p1.x - p2.x, dx2 = p3.x - p2.x, dx3 = p0.x - p1.x + p2.x - p3.x;
    float dy1 = p1.y - p2.y, dy2 = p3.y - p2.y, dy3 = p0.y - p1.y + p2.y - p3.y;
    float det = dx1 * dy2 - dx2 * dy1;
    float a13 = (dx3 * dy2 - dx2 * dy3) / det;
    float a23 = (dx1 * dy3 - dx3 * dy1) / det;
    return mat3(
        p1.x - p0.x + a13 * p1.x, p1.y - p0.y + a13 * p1.y, a13,
        p3.x - p0.x + a23 * p3.x, p3.y - p0.y + a23 * p3.y, a23,
        p0.x, p0.y, 1.0);
}
"#;

fn header(name: &str) -> Option<&'static str> {
    Some(match name {
        "common.h" => COMMON_H,
        "common_blending.h" => COMMON_BLENDING_H,
        "common_blur.h" => COMMON_BLUR_H,
        "common_perspective.h" => COMMON_PERSPECTIVE_H,
        // Headers that only matter for lighting/3D: empty is fine for 2D scenes.
        "common_fragment.h" | "common_vertex.h" | "common_composite.h" | "common_particles.h" | "common_pbr.h"
        | "common_fog.h" | "common_lighting.h" => "",
        _ => return None,
    })
}

/// Expand `#include "x.h"` once each, and drop `#require` lines.
fn expand_includes(src: &str, seen: &mut HashSet<String>, out: &mut String, missing: &mut Vec<String>) {
    for line in src.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("#include") {
            let name = rest.trim().trim_matches(|c| c == '"' || c == '<' || c == '>').to_string();
            if seen.insert(name.clone()) {
                match header(&name) {
                    Some(h) => expand_includes(h, seen, out, missing),
                    None => missing.push(name),
                }
            }
            continue;
        }
        if t.starts_with("#require") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
}

/// Read `[COMBO]` lines and annotated uniforms from a shader source.
pub fn parse_info(src: &str, info: &mut ShaderInfo) {
    for line in src.lines() {
        let t = line.trim();
        if let Some(j) = t.strip_prefix("// [COMBO]") {
            if let Ok(v) = serde_json::from_str::<Value>(j.trim()) {
                if let Some(c) = v.get("combo").and_then(|c| c.as_str()) {
                    let d = v.get("default").and_then(|d| d.as_i64()).unwrap_or(0);
                    info.combos.entry(c.to_string()).or_insert(d);
                }
            }
            continue;
        }
        if !t.starts_with("uniform ") {
            continue;
        }
        let (decl, annot) = match t.split_once("//") {
            Some((d, a)) => (d.trim(), Some(a.trim())),
            None => (t, None),
        };
        let parts: Vec<&str> = decl.trim_end_matches(';').split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let ty = parts[1].to_string();
        let name = parts[2].split('[').next().unwrap_or("").to_string();
        let mut u = UniformInfo { name: name.clone(), ty, material: None, default: None, tex_default: None, tex_combo: None };
        if let Some(a) = annot.and_then(|a| serde_json::from_str::<Value>(a).ok()) {
            u.material = a.get("material").and_then(|m| m.as_str()).map(String::from);
            u.default = a.get("default").cloned();
            if u.ty.starts_with("sampler") {
                u.tex_default = a.get("default").and_then(|d| d.as_str()).map(String::from);
                u.tex_combo = a.get("combo").and_then(|d| d.as_str()).map(String::from);
            }
        }
        info.uniforms.entry(name).or_insert(u);
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Replace whole-word identifiers.
fn replace_word(src: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let b = src.as_bytes();
    let mut i = 0;
    while i < src.len() {
        if src[i..].starts_with(from)
            && (i == 0 || !is_ident_char(b[i - 1] as char))
            && src[i + from.len()..].chars().next().is_none_or(|c| !is_ident_char(c))
        {
            out.push_str(to);
            i += from.len();
        } else {
            let c = src[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// Identifiers used in `#if` / `#elif` expressions (so undefined combos can be set to 0).
fn preprocessor_idents(src: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    for line in src.lines() {
        let t = line.trim_start();
        let expr = if let Some(e) = t.strip_prefix("#if") {
            if t.starts_with("#ifdef") || t.starts_with("#ifndef") {
                continue;
            }
            e
        } else if let Some(e) = t.strip_prefix("#elif") {
            e
        } else {
            continue;
        };
        let expr = expr.split("//").next().unwrap_or("");
        let mut cur = String::new();
        let mut prev_defined = false;
        for c in expr.chars().chain(std::iter::once(' ')) {
            if is_ident_char(c) {
                cur.push(c);
            } else if !cur.is_empty() {
                if cur == "defined" {
                    prev_defined = true;
                } else {
                    if !prev_defined && !cur.chars().next().unwrap().is_ascii_digit() {
                        set.insert(cur.clone());
                    }
                    prev_defined = false;
                }
                cur.clear();
            }
        }
    }
    set
}

/// Drop stray `#endif`s and close unclosed `#if`s (WE's compiler tolerates both).
fn balance_preprocessor(src: &str) -> String {
    let mut depth = 0i32;
    let mut out = String::with_capacity(src.len());
    for line in src.lines() {
        let t = line.trim_start();
        if t.starts_with("#if") {
            depth += 1;
        } else if t.starts_with("#endif") {
            if depth == 0 {
                continue;
            }
            depth -= 1;
        }
        out.push_str(line);
        out.push('\n');
    }
    for _ in 0..depth {
        out.push_str("#endif\n");
    }
    out
}

/// HLSL allows `%` on floats; GLSL doesn't. Rewrite `a % b` as `lwx_mod(a, b)`.
fn rewrite_modulo(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.lines() {
        if line.trim_start().starts_with('#') || !line.contains('%') {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let code_end = line.find("//").unwrap_or(line.len());
        let (code, comment) = line.split_at(code_end);
        let mut chars: Vec<char> = code.chars().collect();
        let mut guard = 0;
        while let Some(pos) = chars.iter().position(|&c| c == '%') {
            guard += 1;
            if guard > 16 {
                break;
            }
            // %= is rare; leave it.
            if chars.get(pos + 1) == Some(&'=') {
                break;
            }
            // Left operand.
            let mut l = pos;
            while l > 0 && chars[l - 1] == ' ' {
                l -= 1;
            }
            let lend = l;
            if l > 0 && chars[l - 1] == ')' {
                let mut d = 0;
                while l > 0 {
                    l -= 1;
                    if chars[l] == ')' {
                        d += 1;
                    } else if chars[l] == '(' {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    }
                }
                while l > 0 && (chars[l - 1].is_alphanumeric() || chars[l - 1] == '_') {
                    l -= 1;
                }
            } else {
                while l > 0 && (chars[l - 1].is_alphanumeric() || chars[l - 1] == '_' || chars[l - 1] == '.') {
                    l -= 1;
                }
            }
            // Right operand.
            let mut r = pos + 1;
            while r < chars.len() && chars[r] == ' ' {
                r += 1;
            }
            let rstart = r;
            if r < chars.len() && chars[r] == '(' {
                let mut d = 0;
                while r < chars.len() {
                    if chars[r] == '(' {
                        d += 1;
                    } else if chars[r] == ')' {
                        d -= 1;
                        if d == 0 {
                            r += 1;
                            break;
                        }
                    }
                    r += 1;
                }
            } else {
                while r < chars.len() && (chars[r].is_alphanumeric() || chars[r] == '_' || chars[r] == '.') {
                    r += 1;
                }
                if r < chars.len() && chars[r] == '(' {
                    let mut d = 0;
                    while r < chars.len() {
                        if chars[r] == '(' {
                            d += 1;
                        } else if chars[r] == ')' {
                            d -= 1;
                            if d == 0 {
                                r += 1;
                                break;
                            }
                        }
                        r += 1;
                    }
                }
            }
            if l == lend || r == rstart {
                break;
            }
            let left: String = chars[l..lend].iter().collect();
            let right: String = chars[rstart..r].iter().collect();
            let rep: Vec<char> = format!("lwx_mod({left}, {right})").chars().collect();
            chars.splice(l..r, rep);
        }
        out.extend(chars);
        out.push_str(comment);
        out.push('\n');
    }
    out
}

/// HLSL lets pixel shaders write to their inputs; GLSL doesn't. Inputs the
/// shader assigns to keep their declaration (the name must match the vertex
/// shader's output for linking) and every other use is renamed to a writable
/// global copy that `main` initialises.
fn mutable_inputs(src: &str) -> String {
    let re = regex::Regex::new(r"^\s*in\s+(\w+)\s+(\w+)\s*;").unwrap();
    let written = |name: &str| {
        let pat = format!(r"\b{}\b(\s*\.\s*\w+|\s*\[[^\]]*\])?\s*([-+*/]?=[^=]|\+\+|--)", regex::escape(name));
        regex::Regex::new(&pat).map(|r| r.is_match(src)).unwrap_or(false)
    };
    let mut inputs: Vec<(String, String)> = vec![];
    for line in src.lines() {
        if let Some(c) = re.captures(line).filter(|c| written(&c[2])) {
            inputs.push((c[1].to_string(), c[2].to_string()));
        }
    }
    if inputs.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + 256);
    for line in src.lines() {
        if let Some(c) = re.captures(line) {
            if let Some((ty, name)) = inputs.iter().find(|(_, n)| *n == c[2]) {
                out.push_str(&format!("in {ty} {name};\n{ty} lwx_w_{name};\n"));
                continue;
            }
        }
        let mut l = line.to_string();
        for (_, name) in &inputs {
            let r = regex::Regex::new(&format!(r"\b{}\b", regex::escape(name))).unwrap();
            l = r.replace_all(&l, format!("lwx_w_{name}").as_str()).into_owned();
        }
        out.push_str(&l);
        out.push('\n');
    }
    let Some(m) = regex::Regex::new(r"void\s+main\s*\(\s*(void)?\s*\)\s*\{").unwrap().find(&out) else { return out };
    let mut copies = String::from("\n");
    for (_, n) in &inputs {
        copies.push_str(&format!("lwx_w_{n} = {n};\n"));
    }
    let end = m.end();
    format!("{}{}{}", &out[..end], copies, &out[end..])
}

pub enum Stage {
    Vertex,
    Fragment,
}

/// Build final GLSL 3.30 source for one stage.
pub fn build(src: &str, stage: Stage, defines: &BTreeMap<String, i64>, missing: &mut Vec<String>) -> String {
    let mut body = String::new();
    let mut seen = HashSet::new();
    expand_includes(src, &mut seen, &mut body, missing);
    let body = rewrite_modulo(&balance_preprocessor(&body));

    // Drop duplicate sampler declarations (headers also declare g_Texture0).
    let mut declared = HashSet::new();
    let mut cleaned = String::with_capacity(body.len());
    for line in body.lines() {
        let t = line.trim();
        if t.starts_with("uniform ") {
            let decl = t.split("//").next().unwrap_or("").trim().trim_end_matches(';');
            let name = decl.split_whitespace().nth(2).unwrap_or("").split('[').next().unwrap_or("").to_string();
            if !name.is_empty() && !declared.insert(name) {
                continue;
            }
        }
        // `precision` statements are not allowed in desktop GLSL 3.30 core for some drivers.
        if t.starts_with("precision ") {
            continue;
        }
        cleaned.push_str(line);
        cleaned.push('\n');
    }
    let mut body = cleaned;

    match stage {
        Stage::Vertex => {
            body = replace_word(&body, "attribute", "in");
            body = replace_word(&body, "varying", "out");
        }
        Stage::Fragment => {
            body = replace_word(&body, "varying", "in");
            body = replace_word(&body, "gl_FragColor", "lwx_FragColor");
            body = mutable_inputs(&body);
        }
    }
    body = replace_word(&body, "texture2D", "texture");
    body = replace_word(&body, "texture2DLod", "textureLod");

    let mut out = String::from("#version 330 core\n");
    for (k, v) in defines {
        out.push_str(&format!("#define {k} {v}\n"));
    }
    // Any other combo tested in #if but never defined -> 0 (GLSL errors on undefined names).
    for id in preprocessor_idents(&body) {
        if !defines.contains_key(&id) && !PRELUDE.contains(&format!("#define {id} ")) && !body.contains(&format!("#define {id}")) {
            out.push_str(&format!("#ifndef {id}\n#define {id} 0\n#endif\n"));
        }
    }
    out.push_str(PRELUDE);
    if let Stage::Fragment = stage {
        out.push_str("out vec4 lwx_FragColor;\n");
    }
    out.push_str("#line 1\n");
    out.push_str(&body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transforms() {
        let src = "// [COMBO] {\"combo\":\"MASK\",\"default\":1}\n#include \"common.h\"\nvarying vec2 v;\nuniform float g_Speed; // {\"material\":\"speed\",\"default\":2}\nvoid main(){\n#if MASK && FOO\ngl_FragColor = texture2D(t, v);\n#endif\n}\n";
        let mut info = ShaderInfo::default();
        parse_info(src, &mut info);
        assert_eq!(info.combos["MASK"], 1);
        assert_eq!(info.uniforms["g_Speed"].material.as_deref(), Some("speed"));
        let mut missing = vec![];
        let out = build(src, Stage::Fragment, &info.combos, &mut missing);
        assert!(out.contains("in vec2 v;"));
        assert!(out.contains("lwx_FragColor = texture(t, v);"));
        assert!(out.contains("#define FOO 0"));
        assert!(out.contains("rotateVec2"));
        assert_eq!(rewrite_modulo("uv.y = (g_Time * s - uv.y ) % 1.;").trim(), "uv.y = lwx_mod((g_Time * s - uv.y ), 1.);");
        assert_eq!(rewrite_modulo("int k = i % 4;").trim(), "int k = lwx_mod(i, 4);");
        assert!(balance_preprocessor("#if A\n#endif\n#endif\n").matches("#endif").count() == 1);
    }
}
