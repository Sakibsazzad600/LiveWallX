//! JSON value helpers and small math for scene parsing.

use serde_json::{Map, Value};

/// User property values (from project.json, overridden by the user's settings).
pub type UserProps = Map<String, Value>;

/// Resolve a scene value: plain value, or `{ "value": X, "user": "prop" }`
/// bound to a user property (optionally with a `condition`).
pub fn resolve(v: &Value, user: &UserProps) -> Value {
    if let Value::Object(o) = v {
        if o.contains_key("value") || o.contains_key("user") {
            if let Some(u) = o.get("user") {
                let (name, cond) = match u {
                    Value::String(s) => (s.clone(), None),
                    Value::Object(uo) => (
                        uo.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string(),
                        uo.get("condition").cloned(),
                    ),
                    _ => (String::new(), None),
                };
                if let Some(val) = user.get(&name) {
                    let val = val.get("value").cloned().unwrap_or_else(|| val.clone());
                    return match cond {
                        Some(c) => Value::Bool(loose_str(&val) == loose_str(&c)),
                        None => val,
                    };
                }
            }
            return o.get("value").cloned().unwrap_or(Value::Null);
        }
    }
    v.clone()
}

pub fn loose_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "1".into() } else { "0".into() },
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(0.0);
            if f.fract() == 0.0 { format!("{}", f as i64) } else { f.to_string() }
        }
        other => other.to_string(),
    }
}

/// Parse "1 2 3", [1,2,3], 5 or true into floats.
pub fn floats(v: &Value) -> Vec<f32> {
    match v {
        Value::String(s) => s.split_whitespace().filter_map(|x| x.parse().ok()).collect(),
        Value::Number(n) => vec![n.as_f64().unwrap_or(0.0) as f32],
        Value::Bool(b) => vec![if *b { 1.0 } else { 0.0 }],
        Value::Array(a) => a.iter().flat_map(floats).collect(),
        Value::Object(o) => o.get("value").map(floats).unwrap_or_default(),
        _ => vec![],
    }
}

pub fn vecn<const N: usize>(v: Option<&Value>, user: &UserProps, def: [f32; N]) -> [f32; N] {
    let Some(v) = v else { return def };
    let f = floats(&resolve(v, user));
    if f.is_empty() {
        return def;
    }
    let mut out = def;
    for i in 0..N {
        out[i] = *f.get(i).unwrap_or(if f.len() == 1 { &f[0] } else { &def[i] });
    }
    out
}

pub fn num(v: Option<&Value>, user: &UserProps, def: f32) -> f32 {
    v.map(|v| floats(&resolve(v, user)).first().copied().unwrap_or(def)).unwrap_or(def)
}

pub fn boolean(v: Option<&Value>, user: &UserProps, def: bool) -> bool {
    match v.map(|v| resolve(v, user)) {
        Some(Value::Bool(b)) => b,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        Some(Value::String(s)) => s == "1" || s.eq_ignore_ascii_case("true"),
        _ => def,
    }
}

pub fn string(v: Option<&Value>, user: &UserProps) -> Option<String> {
    match v.map(|v| resolve(v, user)) {
        Some(Value::String(s)) => Some(s),
        Some(Value::Null) | None => None,
        Some(other) => Some(loose_str(&other)),
    }
}

/// Column-major 4x4 matrix.
pub type Mat4 = [f32; 16];

pub fn identity() -> Mat4 {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]
}

pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut r = [0f32; 16];
    for c in 0..4 {
        for row in 0..4 {
            r[c * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[c * 4 + k]).sum();
        }
    }
    r
}

pub fn ortho(l: f32, r: f32, b: f32, t: f32) -> Mat4 {
    let mut m = identity();
    m[0] = 2.0 / (r - l);
    m[5] = 2.0 / (t - b);
    m[10] = -1.0;
    m[12] = -(r + l) / (r - l);
    m[13] = -(t + b) / (t - b);
    m
}

pub fn translate(x: f32, y: f32, z: f32) -> Mat4 {
    let mut m = identity();
    m[12] = x;
    m[13] = y;
    m[14] = z;
    m
}

pub fn scale(x: f32, y: f32, z: f32) -> Mat4 {
    let mut m = identity();
    m[0] = x;
    m[5] = y;
    m[10] = z;
    m
}

pub fn rotate_z(a: f32) -> Mat4 {
    let (s, c) = a.sin_cos();
    let mut m = identity();
    m[0] = c;
    m[1] = s;
    m[4] = -s;
    m[5] = c;
    m
}

pub fn invert(m: &Mat4) -> Mat4 {
    // General 4x4 inverse (cofactor expansion).
    let a = m;
    let mut inv = [0f32; 16];
    inv[0] = a[5] * a[10] * a[15] - a[5] * a[11] * a[14] - a[9] * a[6] * a[15] + a[9] * a[7] * a[14] + a[13] * a[6] * a[11] - a[13] * a[7] * a[10];
    inv[4] = -a[4] * a[10] * a[15] + a[4] * a[11] * a[14] + a[8] * a[6] * a[15] - a[8] * a[7] * a[14] - a[12] * a[6] * a[11] + a[12] * a[7] * a[10];
    inv[8] = a[4] * a[9] * a[15] - a[4] * a[11] * a[13] - a[8] * a[5] * a[15] + a[8] * a[7] * a[13] + a[12] * a[5] * a[11] - a[12] * a[7] * a[9];
    inv[12] = -a[4] * a[9] * a[14] + a[4] * a[10] * a[13] + a[8] * a[5] * a[14] - a[8] * a[6] * a[13] - a[12] * a[5] * a[10] + a[12] * a[6] * a[9];
    inv[1] = -a[1] * a[10] * a[15] + a[1] * a[11] * a[14] + a[9] * a[2] * a[15] - a[9] * a[3] * a[14] - a[13] * a[2] * a[11] + a[13] * a[3] * a[10];
    inv[5] = a[0] * a[10] * a[15] - a[0] * a[11] * a[14] - a[8] * a[2] * a[15] + a[8] * a[3] * a[14] + a[12] * a[2] * a[11] - a[12] * a[3] * a[10];
    inv[9] = -a[0] * a[9] * a[15] + a[0] * a[11] * a[13] + a[8] * a[1] * a[15] - a[8] * a[3] * a[13] - a[12] * a[1] * a[11] + a[12] * a[3] * a[9];
    inv[13] = a[0] * a[9] * a[14] - a[0] * a[10] * a[13] - a[8] * a[1] * a[14] + a[8] * a[2] * a[13] + a[12] * a[1] * a[10] - a[12] * a[2] * a[9];
    inv[2] = a[1] * a[6] * a[15] - a[1] * a[7] * a[14] - a[5] * a[2] * a[15] + a[5] * a[3] * a[14] + a[13] * a[2] * a[7] - a[13] * a[3] * a[6];
    inv[6] = -a[0] * a[6] * a[15] + a[0] * a[7] * a[14] + a[4] * a[2] * a[15] - a[4] * a[3] * a[14] - a[12] * a[2] * a[7] + a[12] * a[3] * a[6];
    inv[10] = a[0] * a[5] * a[15] - a[0] * a[7] * a[13] - a[4] * a[1] * a[15] + a[4] * a[3] * a[13] + a[12] * a[1] * a[7] - a[12] * a[3] * a[5];
    inv[14] = -a[0] * a[5] * a[14] + a[0] * a[6] * a[13] + a[4] * a[1] * a[14] - a[4] * a[2] * a[13] - a[12] * a[1] * a[6] + a[12] * a[2] * a[5];
    inv[3] = -a[1] * a[6] * a[11] + a[1] * a[7] * a[10] + a[5] * a[2] * a[11] - a[5] * a[3] * a[10] - a[9] * a[2] * a[7] + a[9] * a[3] * a[6];
    inv[7] = a[0] * a[6] * a[11] - a[0] * a[7] * a[10] - a[4] * a[2] * a[11] + a[4] * a[3] * a[10] + a[8] * a[2] * a[7] - a[8] * a[3] * a[6];
    inv[11] = -a[0] * a[5] * a[11] + a[0] * a[7] * a[9] + a[4] * a[1] * a[11] - a[4] * a[3] * a[9] - a[8] * a[1] * a[7] + a[8] * a[3] * a[5];
    inv[15] = a[0] * a[5] * a[10] - a[0] * a[6] * a[9] - a[4] * a[1] * a[10] + a[4] * a[2] * a[9] + a[8] * a[1] * a[6] - a[8] * a[2] * a[5];
    let det = a[0] * inv[0] + a[1] * inv[4] + a[2] * inv[8] + a[3] * inv[12];
    if det.abs() < 1e-12 {
        return identity();
    }
    inv.iter().map(|x| x / det).collect::<Vec<_>>().try_into().unwrap()
}

/// Small deterministic RNG (xorshift).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}
