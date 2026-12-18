//! Wallpaper Engine particle systems (particles/*.json): emitters,
//! initializers, operators and sprite / trail renderers.

use crate::gpu::{self, Gl, TexRef};
use crate::render::SceneRenderer;
use crate::util::{self, Mat4, Rng, UserProps};
use glow::HasContext;
use serde_json::Value;

#[derive(Clone, Copy, Default)]
struct P {
    pos: [f32; 3],
    vel: [f32; 3],
    age: f32,
    life: f32,
    size: f32,
    color: [f32; 3],
    alpha: f32,
    rot: f32,
    rotvel: f32,
    seed: f32,
    frame: f32,
    // Displacement from oscillateposition (applied on top of pos).
    osc: [f32; 3],
}

#[derive(Clone)]
struct Emitter {
    kind: String,
    origin: [f32; 3],
    dmin: [f32; 3],
    dmax: [f32; 3],
    directions: [f32; 3],
    rate: f32,
    instant: u32,
    speedmin: f32,
    speedmax: f32,
    acc: f32,
    fired: bool,
}

#[derive(Clone)]
enum Init {
    Lifetime(f32, f32),
    Size(f32, f32, f32),
    Velocity([f32; 3], [f32; 3]),
    Color([f32; 3], [f32; 3]),
    Alpha(f32, f32),
    Rotation(f32, f32),
    AngularVelocity(f32, f32),
    Turbulent(f32, f32),
    PositionOffset(f32),
}

#[derive(Clone)]
enum Op {
    Movement { gravity: [f32; 3], drag: f32 },
    Angular { force: f32, drag: f32 },
    AlphaFade { fin: f32, fout: f32 },
    SizeChange { t0: f32, t1: f32, v0: f32, v1: f32 },
    AlphaChange { t0: f32, t1: f32, v0: f32, v1: f32 },
    ColorChange { t0: f32, t1: f32, v0: [f32; 3], v1: [f32; 3] },
    OscAlpha { fmin: f32, fmax: f32, smin: f32, smax: f32 },
    OscSize { fmin: f32, fmax: f32, smin: f32, smax: f32 },
    OscPos { fmin: f32, fmax: f32, smin: f32, smax: f32, mask: [f32; 3], pmin: f32, pmax: f32 },
    Turbulence { scale: f32, smin: f32, smax: f32, timescale: f32, mask: [f32; 3] },
    Vortex { center: [f32; 3], inner: f32, outer: f32, sin: f32, sout: f32 },
}

pub struct ParticleSystem {
    emitters: Vec<Emitter>,
    inits: Vec<Init>,
    ops: Vec<Op>,
    tex: TexRef,
    /// Refraction (rain on glass): normal map + strength.
    normal: Option<TexRef>,
    refract: f32,
    blending: String,
    renderer: String,
    trail_len: f32,
    trail_max: f32,
    max: usize,
    parts: Vec<P>,
    rng: Rng,
    time: f32,
    sequence: f32,
    random_frame: bool,
    // Instance override multipliers.
    o_size: f32,
    o_speed: f32,
    o_life: f32,
    o_alpha: f32,
    o_rate: f32,
    o_color: [f32; 3],
    children: Vec<ParticleSystem>,
    verts: Vec<f32>,
}

fn f(v: &Value, k: &str, d: f32) -> f32 {
    util::num(v.get(k), &UserProps::new(), d)
}
fn v3(v: &Value, k: &str, d: [f32; 3]) -> [f32; 3] {
    util::vecn::<3>(v.get(k), &UserProps::new(), d)
}

impl ParticleSystem {
    pub fn load(r: &mut SceneRenderer, gl: &Gl, file: &str, obj: &Value) -> Result<ParticleSystem, String> {
        let def = r.assets.json(file).ok_or_else(|| format!("particle file {file} missing"))?;
        let user = r.opts.user.clone();
        let ov = obj.get("instanceoverride").cloned().unwrap_or(Value::Null);
        let mut ps = Self::from_def(r, gl, &def, &ov, &user, obj.get("id").and_then(|i| i.as_u64()).unwrap_or(1))?;
        // Child systems (e.g. splashes): run alongside the parent.
        if let Some(ch) = def.get("children").and_then(|c| c.as_array()) {
            for c in ch {
                if let Some(name) = c.get("name").and_then(|n| n.as_str()) {
                    if let Some(cd) = r.assets.json(name) {
                        if let Ok(mut cps) = Self::from_def(r, gl, &cd, &ov, &user, 99) {
                            let off = v3(c, "origin", [0.0; 3]);
                            for e in &mut cps.emitters {
                                for k in 0..3 {
                                    e.origin[k] += off[k];
                                }
                            }
                            ps.children.push(cps);
                        }
                    }
                }
            }
        }
        // Pre-simulate "starttime" seconds so the effect is already running.
        let start = f(&def, "starttime", 0.0).min(30.0);
        let mut t = 0.0;
        while t < start {
            ps.update(0.1, t);
            t += 0.1;
        }
        Ok(ps)
    }

    fn from_def(r: &mut SceneRenderer, gl: &Gl, def: &Value, ov: &Value, user: &UserProps, seed: u64) -> Result<ParticleSystem, String> {
        let mat_name = def.get("material").and_then(|m| m.as_str()).unwrap_or("");
        let mat = r.assets.json(mat_name).unwrap_or(Value::Null);
        let pass = mat.get("passes").and_then(|p| p.get(0)).cloned().unwrap_or(Value::Null);
        let tex_name = pass.get("textures").and_then(|t| t.get(0)).and_then(|t| t.as_str()).unwrap_or("particle/default").to_string();
        let tex = r.texture(gl, &tex_name, true);
        let blending = pass.get("blending").and_then(|b| b.as_str()).unwrap_or("translucent").to_string();
        let refract_on = pass.get("combos").and_then(|c| c.get("REFRACT")).and_then(|v| v.as_i64()).unwrap_or(0) == 1;
        let normal = if refract_on {
            let n = pass.get("textures").and_then(|t| t.get(1)).and_then(|t| t.as_str()).map(String::from).unwrap_or_else(|| format!("{tex_name}_normal"));
            Some(r.texture(gl, &n, true))
        } else {
            None
        };
        let consts = pass.get("constantshadervalues").cloned().unwrap_or(Value::Null);
        let refract = consts
            .get("ui_editor_properties_refract_amount")
            .or_else(|| consts.get("refractamount"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.05) as f32;

        let o_count = util::num(ov.get("count"), user, 1.0);
        let o_rate = util::num(ov.get("rate"), user, 1.0);
        let mut o_color = util::vecn::<3>(ov.get("colorn"), user, [1.0, 1.0, 1.0]);
        if ov.get("colorn").is_none() {
            if let Some(c) = ov.get("color") {
                let c = util::vecn::<3>(Some(c), user, [255.0; 3]);
                o_color = [c[0] / 255.0, c[1] / 255.0, c[2] / 255.0];
            }
        }
        let bright = util::num(ov.get("brightness"), user, 1.0);
        for c in &mut o_color {
            *c *= bright;
        }

        let emitters = def
            .get("emitter")
            .and_then(|e| e.as_array())
            .map(|a| {
                a.iter()
                    .map(|e| Emitter {
                        kind: e.get("name").and_then(|n| n.as_str()).unwrap_or("sphererandom").to_string(),
                        origin: v3(e, "origin", [0.0; 3]),
                        dmin: v3(e, "distancemin", [0.0; 3]),
                        dmax: v3(e, "distancemax", [256.0; 3]),
                        directions: v3(e, "directions", [1.0, 1.0, 0.0]),
                        rate: f(e, "rate", 5.0),
                        instant: f(e, "instantaneous", 0.0) as u32,
                        speedmin: f(e, "speedmin", 0.0),
                        speedmax: f(e, "speedmax", 0.0),
                        acc: 0.0,
                        fired: false,
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut inits = vec![];
        for i in def.get("initializer").and_then(|i| i.as_array()).cloned().unwrap_or_default() {
            let name = i.get("name").and_then(|n| n.as_str()).unwrap_or("");
            inits.push(match name {
                "lifetimerandom" => Init::Lifetime(f(&i, "min", 1.0), f(&i, "max", 1.0)),
                "sizerandom" => Init::Size(f(&i, "min", 20.0), f(&i, "max", 20.0), f(&i, "exponent", 1.0)),
                "velocityrandom" => Init::Velocity(v3(&i, "min", [-32.0, -32.0, 0.0]), v3(&i, "max", [32.0, 32.0, 0.0])),
                "colorrandom" => Init::Color(v3(&i, "min", [255.0; 3]), v3(&i, "max", [255.0; 3])),
                "alpharandom" => Init::Alpha(f(&i, "min", 1.0), f(&i, "max", 1.0)),
                "rotationrandom" => Init::Rotation(v3(&i, "min", [0.0; 3])[2], v3(&i, "max", [0.0, 0.0, 6.28])[2]),
                "angularvelocityrandom" => Init::AngularVelocity(v3(&i, "min", [0.0, 0.0, -5.0])[2], v3(&i, "max", [0.0, 0.0, 5.0])[2]),
                "turbulentvelocityrandom" => Init::Turbulent(f(&i, "speedmin", 100.0), f(&i, "speedmax", 250.0)),
                "positionoffsetrandom" => Init::PositionOffset(f(&i, "distance", 0.0)),
                _ => continue,
            });
        }
        let mut ops = vec![];
        for o in def.get("operator").and_then(|o| o.as_array()).cloned().unwrap_or_default() {
            let name = o.get("name").and_then(|n| n.as_str()).unwrap_or("");
            ops.push(match name {
                "movement" => Op::Movement { gravity: v3(&o, "gravity", [0.0; 3]), drag: f(&o, "drag", 0.0) },
                "angularmovement" => Op::Angular { force: v3(&o, "force", [0.0; 3])[2], drag: f(&o, "drag", 0.0) },
                "alphafade" => Op::AlphaFade { fin: f(&o, "fadeintime", 0.5), fout: f(&o, "fadeouttime", 0.5) },
                "sizechange" => Op::SizeChange { t0: f(&o, "starttime", 0.0), t1: f(&o, "endtime", 1.0), v0: f(&o, "startvalue", 1.0), v1: f(&o, "endvalue", 0.0) },
                "alphachange" => Op::AlphaChange { t0: f(&o, "starttime", 0.0), t1: f(&o, "endtime", 1.0), v0: f(&o, "startvalue", 1.0), v1: f(&o, "endvalue", 0.0) },
                "colorchange" => Op::ColorChange { t0: f(&o, "starttime", 0.0), t1: f(&o, "endtime", 1.0), v0: v3(&o, "startvalue", [1.0; 3]), v1: v3(&o, "endvalue", [1.0; 3]) },
                "oscillatealpha" => Op::OscAlpha { fmin: f(&o, "frequencymin", 0.0), fmax: f(&o, "frequencymax", 10.0), smin: f(&o, "scalemin", 0.0), smax: f(&o, "scalemax", 1.0) },
                "oscillatesize" => Op::OscSize { fmin: f(&o, "frequencymin", 0.0), fmax: f(&o, "frequencymax", 10.0), smin: f(&o, "scalemin", 0.8), smax: f(&o, "scalemax", 1.2) },
                "oscillateposition" => Op::OscPos {
                    fmin: f(&o, "frequencymin", 0.0),
                    fmax: f(&o, "frequencymax", 5.0),
                    smin: f(&o, "scalemin", 0.0),
                    smax: f(&o, "scalemax", 1.0),
                    mask: v3(&o, "mask", [1.0, 1.0, 0.0]),
                    pmin: f(&o, "phasemin", 0.0),
                    pmax: f(&o, "phasemax", 6.28),
                },
                "turbulence" => Op::Turbulence {
                    scale: f(&o, "scale", 0.005),
                    smin: f(&o, "speedmin", 500.0),
                    smax: f(&o, "speedmax", 1000.0),
                    timescale: f(&o, "timescale", 1.0),
                    mask: v3(&o, "mask", [1.0, 1.0, 0.0]),
                },
                "vortex" => Op::Vortex {
                    center: v3(&o, "offset", [0.0; 3]),
                    inner: f(&o, "distanceinner", 500.0),
                    outer: f(&o, "distanceouter", 650.0),
                    sin: f(&o, "speedinner", 2500.0),
                    sout: f(&o, "speedouter", 0.0),
                },
                _ => continue,
            });
        }
        let rend = def.get("renderer").and_then(|r| r.get(0)).cloned().unwrap_or(Value::Null);
        let renderer = rend.get("name").and_then(|n| n.as_str()).unwrap_or("sprite").to_string();
        let max = ((f(def, "maxcount", 100.0) * o_count) as usize).clamp(1, 20000);
        let anim = def.get("animationmode").and_then(|a| a.as_str()).unwrap_or("sequence");
        Ok(ParticleSystem {
            emitters,
            inits,
            ops,
            tex,
            normal,
            refract,
            blending,
            renderer,
            trail_len: f(&rend, "length", 0.05),
            trail_max: f(&rend, "maxlength", 10.0),
            max,
            parts: Vec::with_capacity(max),
            rng: Rng::new(seed),
            time: 0.0,
            sequence: f(def, "sequencemultiplier", 1.0),
            random_frame: anim == "randomframe",
            o_size: util::num(ov.get("size"), user, 1.0),
            o_speed: util::num(ov.get("speed"), user, 1.0),
            o_life: util::num(ov.get("lifetime"), user, 1.0),
            o_alpha: util::num(ov.get("alpha"), user, 1.0),
            o_rate: o_rate * o_count,
            o_color,
            children: vec![],
            verts: vec![],
        })
    }

    fn spawn(&mut self, e: &Emitter) {
        if self.parts.len() >= self.max {
            return;
        }
        let r = &mut self.rng;
        let mut p = P { life: 1.0, size: 20.0, color: [1.0; 3], alpha: 1.0, seed: r.next() * 1000.0, ..Default::default() };
        // Position.
        let pos = if e.kind == "boxrandom" {
            let mut v = [0f32; 3];
            for k in 0..3 {
                let m = e.dmax[k].abs();
                let mut x = r.range(-m, m);
                // Keep out of the inner box.
                if e.dmin[k] > 0.0 && x.abs() < e.dmin[k] {
                    x = x.signum() * e.dmin[k];
                }
                v[k] = x;
            }
            v
        } else {
            let a = r.range(0.0, std::f32::consts::TAU);
            let d = r.range(e.dmin[0], e.dmax[0].max(e.dmin[0]));
            [a.cos() * d * e.directions[0], a.sin() * d * e.directions[1], 0.0]
        };
        p.pos = [e.origin[0] + pos[0], e.origin[1] + pos[1], 0.0];
        if e.speedmax > 0.0 {
            let a = r.range(0.0, std::f32::consts::TAU);
            let s = r.range(e.speedmin, e.speedmax);
            p.vel = [a.cos() * s * e.directions[0], a.sin() * s * e.directions[1], 0.0];
        }
        for init in self.inits.clone() {
            let r = &mut self.rng;
            match init {
                Init::Lifetime(a, b) => p.life = r.range(a, b),
                Init::Size(a, b, ex) => p.size = a + (b - a) * r.next().powf(ex.max(0.01)),
                Init::Velocity(a, b) => {
                    for k in 0..2 {
                        p.vel[k] += r.range(a[k], b[k]);
                    }
                }
                Init::Color(a, b) => {
                    let t = r.next();
                    for k in 0..3 {
                        p.color[k] = (a[k] + (b[k] - a[k]) * t) / 255.0;
                    }
                }
                Init::Alpha(a, b) => p.alpha = r.range(a, b),
                Init::Rotation(a, b) => p.rot = r.range(a, b),
                Init::AngularVelocity(a, b) => p.rotvel = r.range(a, b),
                Init::Turbulent(a, b) => {
                    let ang = r.range(0.0, std::f32::consts::TAU);
                    let s = r.range(a, b);
                    p.vel[0] += ang.cos() * s;
                    p.vel[1] += ang.sin() * s;
                }
                Init::PositionOffset(d) => {
                    p.pos[0] += r.range(-d, d);
                    p.pos[1] += r.range(-d, d);
                }
            }
        }
        p.life *= self.o_life;
        p.size *= self.o_size;
        p.alpha *= self.o_alpha;
        for k in 0..3 {
            p.vel[k] *= self.o_speed;
            p.color[k] *= self.o_color[k];
        }
        if self.random_frame {
            p.frame = self.rng.next() * 1000.0;
        }
        self.parts.push(p);
    }

    pub fn update(&mut self, dt: f32, _t: f32) {
        if dt <= 0.0 {
            return;
        }
        self.time += dt;
        let mut emitters = std::mem::take(&mut self.emitters);
        for e in &mut emitters {
            if e.instant > 0 {
                if !e.fired {
                    e.fired = true;
                    for _ in 0..e.instant {
                        let ec = e.clone();
                        self.spawn(&ec);
                    }
                }
                continue;
            }
            e.acc += e.rate * self.o_rate * dt;
            let n = e.acc.floor() as usize;
            e.acc -= n as f32;
            for _ in 0..n.min(2000) {
                let ec = e.clone();
                self.spawn(&ec);
            }
        }
        self.emitters = emitters;

        let time = self.time;
        let ops = &self.ops;
        for p in &mut self.parts {
            p.age += dt;
        }
        self.parts.retain(|p| p.age < p.life);
        let has_move = ops.iter().any(|o| matches!(o, Op::Movement { .. }));
        for p in &mut self.parts {
            let life_t = (p.age / p.life.max(0.001)).clamp(0.0, 1.0);
            for op in ops {
                match *op {
                    Op::Movement { gravity, drag } => {
                        for k in 0..3 {
                            p.vel[k] += gravity[k] * dt;
                            p.vel[k] *= (1.0 - drag * dt).max(0.0);
                        }
                    }
                    Op::Angular { force, drag } => {
                        p.rotvel += force * dt;
                        p.rotvel *= (1.0 - drag * dt).max(0.0);
                    }
                    Op::Turbulence { scale, smin, smax, timescale, mask } => {
                        let n = (p.pos[0] * scale + time * timescale + p.seed).sin() + (p.pos[1] * scale * 1.3 - time * timescale * 0.7).cos();
                        let ang = n * std::f32::consts::PI;
                        let s = smin + (smax - smin) * ((p.seed * 13.7).sin() * 0.5 + 0.5);
                        p.vel[0] += ang.cos() * s * dt * mask[0];
                        p.vel[1] += ang.sin() * s * dt * mask[1];
                    }
                    Op::Vortex { center, inner, outer, sin, sout } => {
                        let dx = p.pos[0] - center[0];
                        let dy = p.pos[1] - center[1];
                        let d = (dx * dx + dy * dy).sqrt().max(0.001);
                        let t = ((d - inner) / (outer - inner).max(0.001)).clamp(0.0, 1.0);
                        let s = sin + (sout - sin) * t;
                        p.vel[0] += -dy / d * s * dt;
                        p.vel[1] += dx / d * s * dt;
                    }
                    Op::OscPos { fmin, fmax, smin, smax, mask, pmin, pmax } => {
                        let h = p.seed;
                        let fr = fmin + (fmax - fmin) * frac(h * 0.123);
                        let sc = smin + (smax - smin) * frac(h * 0.371);
                        let ph = pmin + (pmax - pmin) * frac(h * 0.719);
                        let s = (p.age * fr * std::f32::consts::TAU + ph).sin() * sc;
                        let c = (p.age * fr * std::f32::consts::TAU * 0.83 + ph + 1.3).sin() * sc;
                        p.osc = [s * mask[0], c * mask[1], 0.0];
                    }
                    _ => {}
                }
            }
            if has_move || p.vel != [0.0; 3] {
                for k in 0..3 {
                    p.pos[k] += p.vel[k] * dt;
                }
            }
            p.rot += p.rotvel * dt;
            let _ = life_t;
        }
        for c in &mut self.children {
            c.update(dt, _t);
        }
    }

    /// Alpha, size and color of a particle after the operators.
    fn look(&self, p: &P) -> (f32, f32, [f32; 3]) {
        let t = (p.age / p.life.max(0.001)).clamp(0.0, 1.0);
        let (mut a, mut s, mut c) = (p.alpha, p.size, p.color);
        for op in &self.ops {
            match *op {
                Op::AlphaFade { fin, fout } => {
                    if fin > 0.0 && t < fin {
                        a *= t / fin;
                    }
                    if fout > 0.0 && t > 1.0 - fout {
                        a *= (1.0 - t) / fout;
                    }
                }
                Op::SizeChange { t0, t1, v0, v1 } => s *= lerp_t(t, t0, t1, v0, v1),
                Op::AlphaChange { t0, t1, v0, v1 } => a *= lerp_t(t, t0, t1, v0, v1),
                Op::ColorChange { t0, t1, v0, v1 } => {
                    for k in 0..3 {
                        c[k] *= lerp_t(t, t0, t1, v0[k], v1[k]);
                    }
                }
                Op::OscAlpha { fmin, fmax, smin, smax } => {
                    let fr = fmin + (fmax - fmin) * frac(p.seed * 0.53);
                    let sc = smin + (smax - smin) * frac(p.seed * 0.29);
                    a *= 1.0 - sc * (0.5 + 0.5 * (p.age * fr * std::f32::consts::TAU + p.seed).sin());
                }
                Op::OscSize { fmin, fmax, smin, smax } => {
                    let fr = fmin + (fmax - fmin) * frac(p.seed * 0.61);
                    let k = 0.5 + 0.5 * (p.age * fr * std::f32::consts::TAU + p.seed).sin();
                    s *= smin + (smax - smin) * k;
                }
                _ => {}
            }
        }
        (a.clamp(0.0, 1.0), s.max(0.0), c)
    }

    /// Refracting particles sample the scene behind them.
    pub fn needs_background(&self) -> bool {
        self.normal.is_some() || self.children.iter().any(|c| c.needs_background())
    }

    pub fn draw(&mut self, r: &SceneRenderer, gl: &Gl, model: &Mat4, color: [f32; 4], bg: Option<&gpu::Texture>) {
        let mvp = util::mul(&r.proj, model);
        for c in &mut self.children {
            c.draw(r, gl, model, color, bg);
        }
        if self.parts.is_empty() {
            return;
        }
        let frames = &self.tex.frames;
        let (tw, th) = (self.tex.w as f32 / self.tex.shrink, self.tex.h as f32 / self.tex.shrink);
        let mut verts = std::mem::take(&mut self.verts);
        verts.clear();
        for p in &self.parts {
            let (a, s, c) = self.look(p);
            if a <= 0.002 || s <= 0.01 {
                continue;
            }
            let col = [c[0] * color[0], c[1] * color[1], c[2] * color[2], a * color[3]];
            let pos = [p.pos[0] + p.osc[0], p.pos[1] + p.osc[1]];
            let uv = if frames.is_empty() {
                [0.0, 0.0, 1.0, 1.0]
            } else {
                let fi = if self.random_frame {
                    p.frame as usize % frames.len()
                } else {
                    ((p.age / p.life.max(0.001)) * frames.len() as f32 * self.sequence) as usize % frames.len()
                };
                let fr = frames[fi];
                [fr.x / tw, fr.y / th, (fr.x + fr.w) / tw, (fr.y + fr.h) / th]
            };
            let h = s * 0.5;
            // Sprite: rotated square; trail: stretched along the velocity.
            let (ax, ay, bx, by) = if self.renderer.contains("trail") || self.renderer.contains("rope") {
                let sp = (p.vel[0] * p.vel[0] + p.vel[1] * p.vel[1]).sqrt().max(0.001);
                let len = (sp * self.trail_len).min(self.trail_max * s).max(s) * 0.5;
                let (dx, dy) = (p.vel[0] / sp, p.vel[1] / sp);
                // a = along width, b = along length
                (-dy * h, dx * h, dx * len, dy * len)
            } else {
                let (sn, cs) = p.rot.sin_cos();
                (cs * h, sn * h, -sn * h, cs * h)
            };
            let corner = |sx: f32, sy: f32, u: f32, v: f32| [pos[0] + ax * sx + bx * sy, pos[1] + ay * sx + by * sy, 0.0, u, v, col[0], col[1], col[2], col[3]];
            let (u0, v0, u1, v1) = (uv[0], uv[1], uv[2], uv[3]);
            let q = [corner(-1.0, 1.0, u0, v0), corner(1.0, 1.0, u1, v0), corner(1.0, -1.0, u1, v1), corner(-1.0, 1.0, u0, v0), corner(1.0, -1.0, u1, v1), corner(-1.0, -1.0, u0, v1)];
            for v in q {
                verts.extend_from_slice(&v);
            }
        }
        if !verts.is_empty() {
            let prog = &r.particle_prog;
            unsafe {
                gl.use_program(Some(prog.id));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.tex.id));
            }
            prog.mat4(gl, "u_mvp", &mvp);
            prog.i1(gl, "u_tex", 0);
            match (&self.normal, bg) {
                (Some(n), Some(bg)) => unsafe {
                    gl.active_texture(glow::TEXTURE1);
                    gl.bind_texture(glow::TEXTURE_2D, Some(n.id));
                    gl.active_texture(glow::TEXTURE2);
                    gl.bind_texture(glow::TEXTURE_2D, Some(bg.id));
                    gl.active_texture(glow::TEXTURE0);
                    prog.i1(gl, "u_mode", 1);
                    prog.i1(gl, "u_normal", 1);
                    prog.i1(gl, "u_bg", 2);
                    prog.fv(gl, "u_screen", &[bg.w as f32, bg.h as f32]);
                    prog.f1(gl, "u_refract", self.refract.abs().max(0.01));
                },
                _ => prog.i1(gl, "u_mode", 0),
            }
            gpu::set_blend(gl, &self.blending);
            r.mesh.draw(gl, &verts);
        }
        self.verts = verts;
    }

    pub fn count(&self) -> usize {
        self.parts.len() + self.children.iter().map(|c| c.count()).sum::<usize>()
    }

    pub fn set_rate(&mut self, k: f32) {
        self.o_rate = k;
    }
}

fn frac(x: f32) -> f32 {
    x - x.floor()
}

fn lerp_t(t: f32, t0: f32, t1: f32, v0: f32, v1: f32) -> f32 {
    if t <= t0 {
        v0
    } else if t >= t1 {
        v1
    } else {
        v0 + (v1 - v0) * (t - t0) / (t1 - t0).max(0.0001)
    }
}
