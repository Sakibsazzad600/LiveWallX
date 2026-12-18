//! The scene renderer: builds objects from scene.json and draws a frame.
//!
//! Coordinates: scene units with y up (Wallpaper Engine). Every texture /
//! render target has row 0 = top, so UV (0,0) is top-left everywhere.

use crate::assets::Assets;
use crate::gpu::{self, Gl, Mesh, Program, Quality, Target, TargetPool, TexRef, UploadOpts};
use crate::particles::ParticleSystem;
use crate::shader::{self, ShaderInfo, Stage};
use crate::text::TextLayer;
use crate::util::{self, Mat4, UserProps};
use glow::HasContext;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone)]
pub struct Options {
    pub width: u32,
    pub height: u32,
    pub quality: Quality,
    /// User property values (project.json defaults merged with the user's choices).
    pub user: UserProps,
    /// Folder with system fonts (C:\Windows\Fonts) for fonts not in the package.
    pub fonts_dir: Option<PathBuf>,
    /// File where scripts' localStorage is kept.
    pub storage: Option<PathBuf>,
    /// Compress big textures (BC1/BC3) to save VRAM.
    pub compress_textures: bool,
    /// Folder for cached compressed textures.
    pub cache_dir: Option<PathBuf>,
}

/// Per-frame input from the host.
#[derive(Clone)]
pub struct Inputs {
    /// Seconds since the scene started.
    pub time: f64,
    /// Cursor in 0..1 of the screen, origin top-left.
    pub mouse: [f32; 2],
    pub mouse_down: bool,
    /// Clicks since the last frame (0..1 screen coordinates).
    pub clicks: Vec<[f32; 2]>,
    /// 64 left + 64 right audio bands (0..1).
    pub audio: [f32; 128],
    pub media: crate::script::Media,
}

impl Default for Inputs {
    fn default() -> Self {
        Inputs { time: 0.0, mouse: [0.5, 0.5], mouse_down: false, clicks: vec![], audio: [0.0; 128], media: Default::default() }
    }
}

pub(crate) struct Compiled {
    pub prog: Rc<Program>,
    pub info: Rc<ShaderInfo>,
}

pub(crate) enum PassKind {
    Draw {
        shader: Compiled,
        consts: Map<String, Value>,
        /// Texture per sampler unit (None = previous / default).
        textures: Vec<Option<TexRef>>,
        blending: String,
        target: Option<String>,
        binds: Vec<(usize, String)>,
    },
    Copy {
        source: String,
        target: String,
    },
}

pub(crate) struct Effect {
    pub name: String,
    pub visible: bool,
    pub passes: Vec<PassKind>,
    pub fbos: Vec<(String, f32)>,
}

pub(crate) enum Kind {
    Image { tex: TexRef, custom: Option<PassKind> },
    Particles(Box<ParticleSystem>),
    Text(Box<TextLayer>),
    Sound(crate::script::SoundInfo),
    /// Uses everything drawn behind it as its image (WE "compose layer").
    Compose,
    Empty,
}

pub(crate) struct Obj {
    pub id: i64,
    pub name: String,
    pub parent: Option<i64>,
    pub origin: [f32; 3],
    pub scale: [f32; 3],
    pub angles: [f32; 3],
    pub size: [f32; 2],
    pub alpha: f32,
    pub color: [f32; 3],
    pub brightness: f32,
    pub visible: bool,
    pub parallax: [f32; 2],
    pub blending: String,
    pub kind: Kind,
    pub effects: Vec<Effect>,
    /// Raw JSON (for scripts: initial config).
    pub json: Value,
}

pub struct SceneRenderer {
    pub(crate) assets: Assets,
    pub(crate) opts: Options,
    pub scene_w: f32,
    pub scene_h: f32,
    pub(crate) general: Map<String, Value>,
    pub(crate) objects: Vec<Obj>,
    textures: HashMap<String, TexRef>,
    programs: HashMap<String, Rc<Program>>,
    sources: HashMap<String, Option<(String, String, Rc<ShaderInfo>)>>,
    pub(crate) mesh: Mesh,
    pool: TargetPool,
    scene_rt: Target,
    pub(crate) image_prog: Program,
    blit_prog: Program,
    bloom_extract: Program,
    bloom_blur: Program,
    bloom_add: Program,
    pub(crate) particle_prog: Program,
    /// Visible scene rectangle (x0, y0, x1, y1) in scene units, y up.
    view: [f32; 4],
    pub(crate) proj: Mat4,
    /// Screen pixels per scene unit.
    pub px_per_unit: f32,
    pub warnings: Vec<String>,
    pub(crate) parallax_mouse: [f32; 2],
    pub(crate) last_time: f64,
    pub(crate) scripts: Option<crate::script::ScriptHost>,
    s3tc: bool,
    pub(crate) daytime: f32,
    uses_audio: bool,
    uses_media: bool,
}

const IMAGE_VS: &str = r#"#version 330 core
in vec3 a_Position; in vec2 a_TexCoord; in vec4 a_Color;
uniform mat4 u_mvp; uniform vec4 u_uv;
out vec2 v_uv; out vec4 v_color;
void main() { gl_Position = u_mvp * vec4(a_Position, 1.0); v_uv = a_TexCoord * u_uv.xy + u_uv.zw; v_color = a_Color; }"#;

const IMAGE_FS: &str = r#"#version 330 core
in vec2 v_uv; in vec4 v_color; uniform sampler2D u_tex; uniform vec4 u_color; out vec4 o;
void main() { vec4 c = texture(u_tex, v_uv) * v_color; o = vec4(c.rgb * u_color.rgb, c.a * u_color.a); }"#;

const BLIT_FS: &str = r#"#version 330 core
in vec2 v_uv; uniform sampler2D u_tex; out vec4 o;
void main() { o = vec4(texture(u_tex, v_uv).rgb, 1.0); }"#;

const BLOOM_EXTRACT_FS: &str = r#"#version 330 core
in vec2 v_uv; uniform sampler2D u_tex; uniform float u_threshold; out vec4 o;
void main() { vec3 c = texture(u_tex, v_uv).rgb; float l = max(c.r, max(c.g, c.b)); o = vec4(c * max(l - u_threshold, 0.0) / max(l, 0.0001), 1.0); }"#;

const BLOOM_BLUR_FS: &str = r#"#version 330 core
in vec2 v_uv; uniform sampler2D u_tex; uniform vec2 u_dir; out vec4 o;
void main() {
  vec3 c = texture(u_tex, v_uv).rgb * 0.2270270270;
  c += texture(u_tex, v_uv + u_dir * 1.3846153846).rgb * 0.3162162162;
  c += texture(u_tex, v_uv - u_dir * 1.3846153846).rgb * 0.3162162162;
  c += texture(u_tex, v_uv + u_dir * 3.2307692308).rgb * 0.0702702703;
  c += texture(u_tex, v_uv - u_dir * 3.2307692308).rgb * 0.0702702703;
  o = vec4(c, 1.0);
}"#;

const BLOOM_ADD_FS: &str = r#"#version 330 core
in vec2 v_uv; uniform sampler2D u_tex; uniform vec3 u_tint; uniform float u_strength; out vec4 o;
void main() { o = vec4(texture(u_tex, v_uv).rgb * u_tint * u_strength, 1.0); }"#;

const PARTICLE_VS: &str = r#"#version 330 core
in vec3 a_Position; in vec2 a_TexCoord; in vec4 a_Color;
uniform mat4 u_mvp; out vec2 v_uv; out vec4 v_color;
void main() { gl_Position = u_mvp * vec4(a_Position, 1.0); v_uv = a_TexCoord; v_color = a_Color; }"#;

const PARTICLE_FS: &str = r#"#version 330 core
in vec2 v_uv; in vec4 v_color;
uniform sampler2D u_tex; uniform sampler2D u_normal; uniform sampler2D u_bg;
uniform int u_mode; uniform vec2 u_screen; uniform float u_refract;
out vec4 o;
void main() {
  vec4 c = texture(u_tex, v_uv);
  if (u_mode == 1) {
    // Rain on glass: bend the scene behind with the drop's normal map (X in alpha, Y in green).
    vec4 n = texture(u_normal, v_uv);
    vec2 d = vec2(n.a, n.g) * 2.0 - 1.0;
    vec2 suv = gl_FragCoord.xy / u_screen + d * u_refract;
    vec3 bg = texture(u_bg, suv).rgb;
    float shape = c.a * clamp(length(d) * 3.0, 0.0, 1.0);
    o = vec4(bg * mix(vec3(1.0), v_color.rgb, 0.15) * 1.04, shape * v_color.a);
  } else {
    o = vec4(c.rgb * v_color.rgb, c.a * v_color.a);
  }
}"#;

fn v3(v: &Value, k: &str, user: &UserProps, def: [f32; 3]) -> [f32; 3] {
    util::vecn::<3>(v.get(k), user, def)
}

impl SceneRenderer {
    /// Load a scene. `path` is the wallpaper folder, project.json or scene.pkg.
    pub fn load(gl: &Gl, path: &std::path::Path, opts: Options) -> Result<SceneRenderer, String> {
        let assets = Assets::open(path).map_err(|e| e.to_string())?;
        let scene = assets.json("scene.json").ok_or("scene.json missing or invalid")?;
        let general = scene.get("general").and_then(|g| g.as_object()).cloned().unwrap_or_default();
        let ortho = general.get("orthogonalprojection").cloned().unwrap_or(Value::Null);
        let scene_w = ortho.get("width").and_then(|v| v.as_f64()).unwrap_or(1920.0) as f32;
        let scene_h = ortho.get("height").and_then(|v| v.as_f64()).unwrap_or(1080.0) as f32;

        let image_prog = Program::new(gl, IMAGE_VS, IMAGE_FS)?;
        let blit_prog = Program::new(gl, IMAGE_VS, BLIT_FS)?;
        let bloom_extract = Program::new(gl, IMAGE_VS, BLOOM_EXTRACT_FS)?;
        let bloom_blur = Program::new(gl, IMAGE_VS, BLOOM_BLUR_FS)?;
        let bloom_add = Program::new(gl, IMAGE_VS, BLOOM_ADD_FS)?;
        let particle_prog = Program::new(gl, PARTICLE_VS, PARTICLE_FS)?;
        let s3tc = gl.supported_extensions().iter().any(|e| e.contains("texture_compression_s3tc"));

        let mut r = SceneRenderer {
            assets,
            scene_rt: Target::new(gl, opts.width, opts.height),
            opts,
            scene_w,
            scene_h,
            general,
            objects: vec![],
            textures: HashMap::new(),
            programs: HashMap::new(),
            sources: HashMap::new(),
            mesh: Mesh::new(gl),
            pool: TargetPool::default(),
            image_prog,
            blit_prog,
            bloom_extract,
            bloom_blur,
            bloom_add,
            particle_prog,
            view: [0.0; 4],
            proj: util::identity(),
            px_per_unit: 1.0,
            warnings: vec![],
            parallax_mouse: [0.5, 0.5],
            last_time: 0.0,
            scripts: None,
            s3tc,
            daytime: 0.5,
            uses_audio: false,
            uses_media: false,
        };
        r.update_view();

        let objects = scene.get("objects").and_then(|o| o.as_array()).cloned().unwrap_or_default();
        for o in &objects {
            match r.build_object(gl, o) {
                Ok(obj) => r.objects.push(obj),
                Err(e) => r.warn(format!("{}: {e}", o.get("name").and_then(|n| n.as_str()).unwrap_or("object"))),
            }
        }
        // Scripts (SceneScript) attached to object properties.
        let all = scene.to_string();
        r.uses_audio |= all.contains("registerAudioBuffers");
        r.uses_media |= all.contains("mediaPropertiesChanged") || all.contains("mediaPlaybackChanged") || all.contains("mediaThumbnailChanged") || all.contains("mediaTimelineChanged");
        r.scripts = crate::script::ScriptHost::new(&mut r);
        Ok(r)
    }

    pub(crate) fn warn(&mut self, w: String) {
        if !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }

    fn update_view(&mut self) {
        // "Cover": fill the screen, crop the overflow (Wallpaper Engine default).
        let (sw, sh) = (self.opts.width as f32, self.opts.height as f32);
        let k = (sw / self.scene_w).max(sh / self.scene_h);
        let (vw, vh) = (sw / k, sh / k);
        let x0 = (self.scene_w - vw) / 2.0;
        let y0 = (self.scene_h - vh) / 2.0;
        self.view = [x0, y0, x0 + vw, y0 + vh];
        // Flip y so the top of the scene lands in row 0.
        self.proj = util::ortho(x0, x0 + vw, y0 + vh, y0);
        self.px_per_unit = k;
    }

    pub fn resize(&mut self, gl: &Gl, w: u32, h: u32) {
        self.opts.width = w;
        self.opts.height = h;
        let old = std::mem::replace(&mut self.scene_rt, Target::new(gl, w, h));
        old.delete(gl);
        self.pool.clear(gl);
        self.update_view();
    }

    // ------------------------------------------------------------ resources

    fn upload_opts(&self) -> UploadOpts {
        let (w, h) = (self.opts.width.max(1), self.opts.height.max(1));
        let (mw, mh) = match self.opts.quality {
            Quality::Full => (16384, 16384),
            Quality::Screen => (w, h),
            Quality::Low => ((w / 2).max(1), (h / 2).max(1)),
        };
        // Allow non-matching aspect: limit by the larger screen side.
        let m = mw.max(mh);
        UploadOpts { max_w: m, max_h: m, mipmaps: false, s3tc: self.s3tc, compress: self.opts.compress_textures, cache: None }
    }

    /// Texture by material name ("masks/x" -> materials/masks/x.tex), or a built-in.
    pub(crate) fn texture(&mut self, gl: &Gl, name: &str, mipmaps: bool) -> TexRef {
        let key = format!("{name}|{mipmaps}");
        if let Some(t) = self.textures.get(&key) {
            return t.clone();
        }
        let path = format!("materials/{name}.tex");
        let t = match self.assets.read(&path).map(|b| crate::tex::parse(&b)) {
            Some(Ok(tex)) if !tex.is_video => {
                let mut o = self.upload_opts();
                o.mipmaps = mipmaps;
                if let Some(dir) = &self.opts.cache_dir {
                    // Key: package identity + texture name.
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    use std::hash::{Hash, Hasher};
                    self.assets.dir.hash(&mut h);
                    self.assets.pkg.as_ref().and_then(|p| p.size_of(&path)).hash(&mut h);
                    path.hash(&mut h);
                    o.cache = Some((dir.clone(), format!("{:016x}", h.finish())));
                }
                match gpu::upload_tex(gl, &tex, &o) {
                    Ok(t) => Rc::new(t),
                    Err(e) => {
                        self.warn(format!("texture {name}: {e}"));
                        Rc::new(gpu::builtin(gl, name))
                    }
                }
            }
            Some(Ok(_)) => {
                self.warn(format!("video texture not supported: {name}"));
                Rc::new(gpu::builtin(gl, "util/black"))
            }
            Some(Err(e)) => {
                self.warn(format!("texture {name}: {e}"));
                Rc::new(gpu::builtin(gl, name))
            }
            None => Rc::new(gpu::builtin(gl, name)),
        };
        self.textures.insert(key, t.clone());
        t
    }

    fn shader_source(&mut self, name: &str) -> Option<(String, String, Rc<ShaderInfo>)> {
        if let Some(s) = self.sources.get(name) {
            return s.clone();
        }
        let vs = self.assets.read_string(&format!("shaders/{name}.vert"));
        let fs = self.assets.read_string(&format!("shaders/{name}.frag"));
        let res = match (vs, fs) {
            (Some(v), Some(f)) => {
                let mut info = ShaderInfo::default();
                shader::parse_info(&v, &mut info);
                shader::parse_info(&f, &mut info);
                Some((v, f, Rc::new(info)))
            }
            _ => None,
        };
        self.sources.insert(name.to_string(), res.clone());
        res
    }

    /// Compile a WE shader with the given combos.
    pub(crate) fn compile(&mut self, gl: &Gl, name: &str, combos: &BTreeMap<String, i64>) -> Result<Compiled, String> {
        let (vs, fs, info) = self.shader_source(name).ok_or_else(|| format!("shader {name} not found"))?;
        let mut defs = info.combos.clone();
        for (k, v) in combos {
            defs.insert(k.clone(), *v);
        }
        let key = format!("{name}|{defs:?}");
        if let Some(p) = self.programs.get(&key) {
            return Ok(Compiled { prog: p.clone(), info });
        }
        if vs.contains("AudioSpectrum") || fs.contains("AudioSpectrum") {
            self.uses_audio = true;
        }
        let mut missing = vec![];
        let v = shader::build(&vs, Stage::Vertex, &defs, &mut missing);
        let f = shader::build(&fs, Stage::Fragment, &defs, &mut missing);
        for m in missing {
            self.warn(format!("{name}: unknown include {m}"));
        }
        let prog = Rc::new(Program::new(gl, &v, &f).map_err(|e| format!("{name}: {e}"))?);
        self.programs.insert(key, prog.clone());
        Ok(Compiled { prog, info })
    }

    // ------------------------------------------------------------ building

    fn build_object(&mut self, gl: &Gl, o: &Value) -> Result<Obj, String> {
        let user = self.opts.user.clone();
        let mut obj = Obj {
            id: o.get("id").and_then(|i| i.as_i64()).unwrap_or(-1),
            name: o.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string(),
            parent: o.get("parent").and_then(|p| p.as_i64()),
            origin: v3(o, "origin", &user, [self.scene_w / 2.0, self.scene_h / 2.0, 0.0]),
            scale: v3(o, "scale", &user, [1.0, 1.0, 1.0]),
            angles: v3(o, "angles", &user, [0.0, 0.0, 0.0]),
            size: util::vecn::<2>(o.get("size"), &user, [0.0, 0.0]),
            alpha: util::num(o.get("alpha"), &user, 1.0),
            color: v3(o, "color", &user, [1.0, 1.0, 1.0]),
            brightness: util::num(o.get("brightness"), &user, 1.0),
            visible: util::boolean(o.get("visible"), &user, true),
            parallax: util::vecn::<2>(o.get("parallaxDepth"), &user, [1.0, 1.0]),
            blending: "translucent".into(),
            kind: Kind::Empty,
            effects: vec![],
            json: o.clone(),
        };

        if let Some(img) = o.get("image").and_then(|i| i.as_str()) {
            if img.starts_with("models/util/") && !self.assets.exists(img) {
                if img.contains("solid") {
                    let tex = Rc::new(gpu::builtin(gl, "util/white"));
                    if obj.size == [0.0, 0.0] {
                        obj.size = [self.scene_w, self.scene_h];
                    }
                    obj.kind = Kind::Image { tex, custom: None };
                } else if img.contains("compose") || img.contains("fullscreen") || img.contains("project") {
                    if obj.size == [0.0, 0.0] || img.contains("fullscreen") {
                        obj.size = [self.scene_w, self.scene_h];
                        obj.origin = [self.scene_w / 2.0, self.scene_h / 2.0, 0.0];
                    }
                    obj.kind = Kind::Compose;
                } else {
                    self.warn(format!("{}: unknown built-in model {img}", obj.name));
                }
                let mut failed = 0;
                if let Some(effs) = o.get("effects").and_then(|e| e.as_array()) {
                    for e in effs {
                        match self.build_effect(gl, e) {
                            Ok(Some(eff)) => obj.effects.push(eff),
                            Ok(None) => {}
                            Err(err) => {
                                failed += 1;
                                self.warn(format!("{}: {err}", obj.name));
                            }
                        }
                    }
                }
                // A plain colored layer whose effect failed would cover the scene: hide it.
                if failed > 0 && img.contains("solid") {
                    obj.visible = false;
                }
                return Ok(obj);
            }
            let model = self.assets.json(img).ok_or_else(|| format!("model {img} missing"))?;
            if model.get("puppet").is_some() {
                self.warn(format!("{}: puppet animation not supported yet (shown still)", obj.name));
            }
            let fullscreen = model.get("fullscreen").and_then(|f| f.as_bool()).unwrap_or(false);
            let mat_name = model.get("material").and_then(|m| m.as_str()).ok_or("model without material")?;
            let mat = self.assets.json(mat_name).ok_or_else(|| format!("material {mat_name} missing"))?;
            let pass = mat.get("passes").and_then(|p| p.get(0)).cloned().unwrap_or(Value::Null);
            let shader_name = pass.get("shader").and_then(|s| s.as_str()).unwrap_or("genericimage2").to_string();
            obj.blending = pass.get("blending").and_then(|b| b.as_str()).unwrap_or("translucent").to_string();
            let tex_name = pass.get("textures").and_then(|t| t.get(0)).and_then(|t| t.as_str()).unwrap_or("util/white").to_string();
            let tex = self.texture(gl, &tex_name, false);
            if fullscreen || obj.size == [0.0, 0.0] {
                obj.size = if fullscreen {
                    [self.scene_w, self.scene_h]
                } else {
                    [tex.img_w as f32 / tex.shrink, tex.img_h as f32 / tex.shrink]
                };
            }
            // Images with their own (non-generic) material shader.
            let custom = if shader_name.starts_with("generic") {
                None
            } else {
                match self.build_pass(gl, &pass, None, None) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        self.warn(e);
                        None
                    }
                }
            };
            obj.kind = Kind::Image { tex, custom };
        } else if let Some(p) = o.get("particle").and_then(|p| p.as_str()) {
            let ps = ParticleSystem::load(self, gl, p, o)?;
            obj.kind = Kind::Particles(Box::new(ps));
        } else if o.get("text").is_some() {
            let t = TextLayer::new(self, gl, o)?;
            if obj.size == [0.0, 0.0] {
                obj.size = t.size();
            }
            obj.kind = Kind::Text(Box::new(t));
        } else if let Some(s) = o.get("sound") {
            obj.kind = Kind::Sound(crate::script::SoundInfo::from_json(s, o));
        } else if o.get("model").is_some() {
            self.warn(format!("{}: 3D models not supported yet", obj.name));
        } else if o.get("light").is_some() {
            // Lights only matter for 3D/lit materials.
        }

        // Effects.
        if let Some(effs) = o.get("effects").and_then(|e| e.as_array()) {
            for e in effs {
                match self.build_effect(gl, e) {
                    Ok(Some(eff)) => obj.effects.push(eff),
                    Ok(None) => {}
                    Err(err) => self.warn(format!("{}: {err}", obj.name)),
                }
            }
        }
        Ok(obj)
    }

    fn build_effect(&mut self, gl: &Gl, e: &Value) -> Result<Option<Effect>, String> {
        let user = self.opts.user.clone();
        let file = e.get("file").and_then(|f| f.as_str()).ok_or("effect without file")?;
        let visible = util::boolean(e.get("visible"), &user, true);
        let def = self.assets.json(file).ok_or_else(|| format!("effect {file} missing"))?;
        let fbos = def
            .get("fbos")
            .and_then(|f| f.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|f| {
                        let n = f.get("name")?.as_str()?.to_string();
                        let s = f.get("scale").and_then(|s| s.as_f64()).unwrap_or(1.0) as f32;
                        Some((n, s.max(1.0)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let scene_passes = e.get("passes").and_then(|p| p.as_array()).cloned().unwrap_or_default();
        let mut passes = vec![];
        let mut mat_index = 0;
        for p in def.get("passes").and_then(|p| p.as_array()).cloned().unwrap_or_default() {
            if let Some(cmd) = p.get("command").and_then(|c| c.as_str()) {
                if cmd == "copy" {
                    passes.push(PassKind::Copy {
                        source: p.get("source").and_then(|s| s.as_str()).unwrap_or("previous").to_string(),
                        target: p.get("target").and_then(|s| s.as_str()).unwrap_or("").to_string(),
                    });
                }
                continue;
            }
            let Some(mat_name) = p.get("material").and_then(|m| m.as_str()) else { continue };
            let mat = self.assets.json(mat_name).ok_or_else(|| format!("material {mat_name} missing"))?;
            let mpass = mat.get("passes").and_then(|x| x.get(0)).cloned().unwrap_or(Value::Null);
            let over = scene_passes.get(mat_index).cloned();
            mat_index += 1;
            let mut pk = self.build_pass(gl, &mpass, over.as_ref(), Some(&p))?;
            if let PassKind::Draw { target, binds, .. } = &mut pk {
                *target = p.get("target").and_then(|t| t.as_str()).map(String::from);
                *binds = p
                    .get("bind")
                    .and_then(|b| b.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|b| Some((b.get("index")?.as_u64()? as usize, b.get("name")?.as_str()?.to_string())))
                            .collect()
                    })
                    .unwrap_or_default();
            }
            passes.push(pk);
        }
        Ok(Some(Effect { name: file.to_string(), visible, passes, fbos }))
    }

    /// Compile one material pass, applying scene overrides (combos, textures, constants).
    fn build_pass(&mut self, gl: &Gl, mpass: &Value, over: Option<&Value>, _def: Option<&Value>) -> Result<PassKind, String> {
        let user = self.opts.user.clone();
        let shader_name = mpass.get("shader").and_then(|s| s.as_str()).ok_or("pass without shader")?.to_string();
        let mut combos: BTreeMap<String, i64> = BTreeMap::new();
        let mut add_combos = |v: Option<&Value>| {
            if let Some(Value::Object(c)) = v {
                for (k, v) in c {
                    let n = util::floats(&util::resolve(v, &user)).first().copied().unwrap_or(0.0) as i64;
                    combos.insert(k.clone(), n);
                }
            }
        };
        add_combos(mpass.get("combos"));
        add_combos(over.and_then(|o| o.get("combos")));

        let mut tex_names: Vec<Option<String>> = mpass
            .get("textures")
            .and_then(|t| t.as_array())
            .map(|a| a.iter().map(|t| t.as_str().map(String::from)).collect())
            .unwrap_or_default();
        if let Some(ot) = over.and_then(|o| o.get("textures")).and_then(|t| t.as_array()) {
            for (i, t) in ot.iter().enumerate() {
                if let Some(s) = t.as_str() {
                    if tex_names.len() <= i {
                        tex_names.resize(i + 1, None);
                    }
                    tex_names[i] = Some(s.to_string());
                }
            }
        }
        // Texture-enabled combos (e.g. MASK=1 when a mask texture is set).
        let (_, _, info) = self.shader_source(&shader_name).ok_or_else(|| format!("shader {shader_name} not found"))?;
        for u in info.uniforms.values() {
            if let (Some(c), Some(idx)) = (&u.tex_combo, u.name.strip_prefix("g_Texture").and_then(|n| n.parse::<usize>().ok())) {
                let has = tex_names.get(idx).is_some_and(|t| t.is_some());
                combos.entry(c.clone()).or_insert(if has { 1 } else { 0 });
            }
        }
        let shader = self.compile(gl, &shader_name, &combos)?;

        let mut consts = mpass.get("constantshadervalues").and_then(|c| c.as_object()).cloned().unwrap_or_default();
        if let Some(oc) = over.and_then(|o| o.get("constantshadervalues")).and_then(|c| c.as_object()) {
            for (k, v) in oc {
                consts.insert(k.clone(), util::resolve(v, &user));
            }
        }
        // Load textures (units >= 1; unit 0 is the previous result for effects).
        let mut textures: Vec<Option<TexRef>> = vec![];
        for i in 0..8 {
            let uname = format!("g_Texture{i}");
            let declared = shader.info.uniforms.get(&uname);
            let name = tex_names.get(i).cloned().flatten().or_else(|| {
                if i == 0 {
                    None
                } else {
                    declared.and_then(|u| u.tex_default.clone())
                }
            });
            let t = match name {
                Some(n) => Some(self.texture(gl, &n, false)),
                None if i > 0 && declared.is_some() => Some(self.texture(gl, "util/white", false)),
                None => None,
            };
            textures.push(t);
        }
        Ok(PassKind::Draw {
            shader,
            consts,
            textures,
            blending: mpass.get("blending").and_then(|b| b.as_str()).unwrap_or("normal").to_string(),
            target: None,
            binds: vec![],
        })
    }

    // ------------------------------------------------------------ drawing

    /// Set the standard + material uniforms for a pass.
    #[allow(clippy::too_many_arguments)]
    fn pass_uniforms(&self, gl: &Gl, c: &Compiled, consts: &Map<String, Value>, mvp: &Mat4, bound: &[Option<&gpu::Texture>], inp: &Inputs) {
        let p = &c.prog;
        unsafe { gl.use_program(Some(p.id)) };
        p.mat4(gl, "g_ModelViewProjectionMatrix", mvp);
        p.mat4(gl, "g_ModelViewProjectionMatrixInverse", &util::invert(mvp));
        p.mat4(gl, "g_ModelMatrix", &util::identity());
        p.mat4(gl, "g_ViewProjectionMatrix", mvp);
        p.f1(gl, "g_Time", inp.time as f32);
        p.f1(gl, "g_Daytime", self.daytime);
        p.fv(gl, "g_PointerPosition", &inp.mouse);
        p.fv(gl, "g_PointerPositionLast", &inp.mouse);
        p.fv(gl, "g_ParallaxPosition", &self.parallax_mouse);
        p.fv(gl, "g_Screen", &[self.opts.width as f32, self.opts.height as f32, self.opts.width as f32 / self.opts.height.max(1) as f32]);
        p.f1(gl, "g_UserAlpha", 1.0);
        p.f1(gl, "g_Alpha", 1.0);
        p.fv(gl, "g_Color", &[1.0, 1.0, 1.0]);
        p.f1(gl, "g_Brightness", 1.0);
        for (i, t) in bound.iter().enumerate() {
            p.i1(gl, &format!("g_Texture{i}"), i as i32);
            if let Some(t) = t {
                p.fv(gl, &format!("g_Texture{i}Resolution"), &t.resolution());
                if i == 0 {
                    p.fv(gl, "g_TexelSize", &[1.0 / t.w as f32, 1.0 / t.h as f32]);
                    p.fv(gl, "g_TexelSizeHalf", &[0.5 / t.w as f32, 0.5 / t.h as f32]);
                }
            }
        }
        // Audio spectrum uniforms.
        for n in [16usize, 32, 64] {
            for (side, off) in [("Left", 0usize), ("Right", 64usize)] {
                let name = format!("g_AudioSpectrum{n}{side}");
                if p.loc(gl, &name).is_some() || p.loc(gl, &format!("{name}[0]")).is_some() {
                    let step = 64 / n;
                    let v: Vec<f32> = (0..n).map(|i| (0..step).map(|k| inp.audio[off + i * step + k]).sum::<f32>() / step as f32).collect();
                    p.farr(gl, &name, &v);
                }
            }
        }
        // Material constants (defaults from the shader annotations).
        for u in c.info.uniforms.values() {
            if u.ty.starts_with("sampler") || !u.name.starts_with("g_") {
                continue;
            }
            let val = u.material.as_ref().and_then(|m| consts.get(m)).cloned().or_else(|| u.default.clone());
            let Some(val) = val else { continue };
            let f = util::floats(&util::resolve(&val, &self.opts.user));
            if f.is_empty() {
                continue;
            }
            match u.ty.as_str() {
                "float" => p.f1(gl, &u.name, f[0]),
                "vec2" | "vec3" | "vec4" => {
                    let n = u.ty[3..].parse::<usize>().unwrap_or(4);
                    let mut v = f.clone();
                    v.resize(n, *f.last().unwrap_or(&0.0));
                    p.fv(gl, &u.name, &v[..n]);
                }
                "int" | "bool" => p.i1(gl, &u.name, f[0] as i32),
                _ => {}
            }
        }
    }

    fn bind_textures(gl: &Gl, bound: &[Option<&gpu::Texture>]) {
        unsafe {
            for (i, t) in bound.iter().enumerate() {
                gl.active_texture(glow::TEXTURE0 + i as u32);
                gl.bind_texture(glow::TEXTURE_2D, t.map(|t| t.id));
            }
            gl.active_texture(glow::TEXTURE0);
        }
    }

    /// Model matrix of an object (with parents and parallax).
    pub(crate) fn model(&self, i: usize) -> Mat4 {
        let o = &self.objects[i];
        let mut origin = o.origin;
        if util_bool(&self.general, "cameraparallax") {
            let amount = util_num(&self.general, "cameraparallaxamount", 0.5);
            let infl = util_num(&self.general, "cameraparallaxmouseinfluence", 0.5);
            let k = amount * infl * 0.25 * self.scene_w;
            origin[0] -= (self.parallax_mouse[0] - 0.5) * k * o.parallax[0];
            origin[1] += (self.parallax_mouse[1] - 0.5) * k * o.parallax[1];
        }
        let local = util::mul(
            &util::mul(&util::translate(origin[0], origin[1], 0.0), &util::rotate_z(o.angles[2])),
            &util::scale(o.scale[0], o.scale[1], 1.0),
        );
        match o.parent.and_then(|p| self.objects.iter().position(|x| x.id == p)) {
            Some(pi) if pi != i => {
                // Child origin is relative to the parent's origin.
                let pm = self.model(pi);
                util::mul(&pm, &local)
            }
            _ => local,
        }
    }

    fn is_visible(&self, i: usize) -> bool {
        let o = &self.objects[i];
        // Debug aid: LWX_DEBUG_HIDE=id,id hides objects.
        if let Ok(h) = std::env::var("LWX_DEBUG_HIDE") {
            if h.split(',').any(|x| x.trim() == o.id.to_string()) {
                return false;
            }
        }
        if !o.visible || o.alpha <= 0.001 {
            return false;
        }
        match o.parent.and_then(|p| self.objects.iter().position(|x| x.id == p)) {
            Some(pi) if pi != i => self.is_visible(pi),
            _ => true,
        }
    }

    /// Run an object's effect chain starting from `src`; returns the result target.
    fn run_effects(&mut self, gl: &Gl, i: usize, src: Target, w: f32, h: f32, inp: &Inputs) -> Target {
        let mut cur = src;
        let (fw, fh) = (cur.tex.w, cur.tex.h);
        let _ = (w, h);
        // Effect passes draw a clip-space quad (WE shaders may use a_Position directly).
        // Top edge (v=0) at y=-1 keeps row 0 = top in our targets.
        let mvp = util::identity();
        let quad = Mesh::quad(2.0, -2.0, [0.0, 0.0, 1.0, 1.0], [1.0; 4]);
        let effects = std::mem::take(&mut self.objects[i].effects);
        for e in effects.iter().filter(|e| e.visible) {
            let mut named: HashMap<String, Target> = HashMap::new();
            for (n, s) in &e.fbos {
                let t = self.pool.get(gl, ((fw as f32 / s) as u32).max(1), ((fh as f32 / s) as u32).max(1));
                t.clear(gl, [0.0; 4]);
                named.insert(n.clone(), t);
            }
            for p in &e.passes {
                match p {
                    PassKind::Copy { source, target } => {
                        let src_tex = if source == "previous" { &cur.tex } else { named.get(source).map(|t| &t.tex).unwrap_or(&cur.tex) };
                        if let Some(dst) = named.get(target) {
                            dst.bind(gl);
                            unsafe { gl.use_program(Some(self.blit_prog.id)) };
                            self.image_prog_setup(gl, &self.blit_prog, &mvp, [1.0; 4]);
                            Self::bind_textures(gl, &[Some(src_tex)]);
                            gpu::set_blend(gl, "normal");
                            self.mesh.draw(gl, &quad);
                        }
                    }
                    PassKind::Draw { shader, consts, textures, blending, target, binds } => {
                        let out = match target.as_ref().and_then(|t| named.remove(t)) {
                            Some(t) => (t, target.clone()),
                            None => (self.pool.get(gl, fw, fh), None),
                        };
                        out.0.clear(gl, [0.0; 4]);
                        let mut bound: Vec<Option<&gpu::Texture>> = textures.iter().map(|t| t.as_deref()).collect();
                        bound[0] = Some(&cur.tex);
                        for (idx, name) in binds {
                            if *idx >= bound.len() {
                                continue;
                            }
                            bound[*idx] = if name == "previous" { Some(&cur.tex) } else { named.get(name).map(|t| &t.tex).or(Some(&cur.tex)) };
                        }
                        out.0.bind(gl);
                        self.pass_uniforms(gl, shader, consts, &mvp, &bound, inp);
                        Self::bind_textures(gl, &bound);
                        gpu::set_blend(gl, blending);
                        self.mesh.draw(gl, &quad);
                        match out.1 {
                            Some(name) => {
                                named.insert(name, out.0);
                            }
                            None => {
                                let old = std::mem::replace(&mut cur, out.0);
                                self.pool.put(old);
                            }
                        }
                    }
                }
            }
            for (_, t) in named {
                self.pool.put(t);
            }
        }
        self.objects[i].effects = effects;
        cur
    }

    fn image_prog_setup(&self, gl: &Gl, p: &Program, mvp: &Mat4, color: [f32; 4]) {
        unsafe { gl.use_program(Some(p.id)) };
        p.mat4(gl, "u_mvp", mvp);
        p.fv(gl, "u_uv", &[1.0, 1.0, 0.0, 0.0]);
        p.fv(gl, "u_color", &color);
        p.i1(gl, "u_tex", 0);
    }

    /// Draw one object into the scene target.
    fn draw_object(&mut self, gl: &Gl, i: usize, inp: &Inputs) {
        let model = self.model(i);
        let mvp = util::mul(&self.proj, &model);
        let o = &self.objects[i];
        let color = [o.color[0] * o.brightness, o.color[1] * o.brightness, o.color[2] * o.brightness, o.alpha];
        // Text layers take the size of their rendered text.
        let size = match &o.kind {
            Kind::Text(t) => t.size(),
            _ => o.size,
        };
        let (w, h) = (size[0].max(1.0), size[1].max(1.0));
        let has_fx = o.effects.iter().any(|e| e.visible);
        let blending = o.blending.clone();

        // Source texture for image/text layers.
        let (tex, uv): (Option<TexRef>, [f32; 4]) = match &o.kind {
            Kind::Image { tex, .. } => (Some(tex.clone()), [tex.img_w as f32 / tex.w as f32, tex.img_h as f32 / tex.h as f32, 0.0, 0.0]),
            Kind::Text(t) => (t.texture(), [1.0, 1.0, 0.0, 0.0]),
            Kind::Particles(_) => {
                let mut ps = match std::mem::replace(&mut self.objects[i].kind, Kind::Empty) {
                    Kind::Particles(p) => p,
                    _ => unreachable!(),
                };
                let bg = if ps.needs_background() { Some(self.copy_scene(gl)) } else { None };
                self.scene_rt.bind(gl);
                ps.draw(self, gl, &model, color, bg.as_ref().map(|t| &t.tex));
                if let Some(bg) = bg {
                    self.pool.put(bg);
                }
                self.objects[i].kind = Kind::Particles(ps);
                return;
            }
            Kind::Compose => {
                // What is already drawn behind this layer becomes its texture.
                let bg = self.copy_scene(gl);
                let (x0, y0) = xform(&mvp, -w / 2.0, h / 2.0);
                let (x1, y1) = xform(&mvp, w / 2.0, -h / 2.0);
                let uv = [(x1 - x0) / 2.0, (y1 - y0) / 2.0, (x0 + 1.0) / 2.0, (y0 + 1.0) / 2.0];
                self.draw_textured(gl, i, inp, &bg.tex, uv, w, h, &mvp, color, &blending, has_fx, None);
                self.pool.put(bg);
                return;
            }
            _ => (None, [1.0; 4]),
        };
        let Some(tex) = tex else { return };
        self.draw_textured(gl, i, inp, &tex, uv, w, h, &mvp, color, &blending, has_fx, None);
    }

    /// Copy what has been drawn so far (for refraction / compose layers).
    fn copy_scene(&mut self, gl: &Gl) -> Target {
        let t = self.pool.get(gl, self.scene_rt.tex.w, self.scene_rt.tex.h);
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.scene_rt.fbo));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(t.fbo));
            let (w, h) = (t.tex.w as i32, t.tex.h as i32);
            gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::NEAREST);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        t
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_textured(&mut self, gl: &Gl, i: usize, inp: &Inputs, tex: &gpu::Texture, uv: [f32; 4], w: f32, h: f32, mvp: &Mat4, color: [f32; 4], blending: &str, has_fx: bool, keep: Option<Target>) {
        let o = &self.objects[i];
        let mvp = *mvp;
        let blending = blending.to_string();
        if !has_fx {
            self.scene_rt.bind(gl);
            if let Kind::Image { custom: Some(PassKind::Draw { shader, consts, textures, .. }), .. } = &self.objects[i].kind {
                let mut bound: Vec<Option<&gpu::Texture>> = textures.iter().map(|t| t.as_deref()).collect();
                bound[0] = Some(tex);
                self.pass_uniforms(gl, shader, consts, &mvp, &bound, inp);
                Self::bind_textures(gl, &bound);
            } else {
                self.image_prog_setup(gl, &self.image_prog, &mvp, color);
                self.image_prog.fv(gl, "u_uv", &uv);
                Self::bind_textures(gl, &[Some(tex)]);
            }
            gpu::set_blend(gl, &blending);
            self.mesh.draw(gl, &Mesh::quad(w, h, [0.0, 0.0, 1.0, 1.0], [1.0; 4]));
            if let Some(k) = keep {
                self.pool.put(k);
            }
            return;
        }

        // Effects: render the layer at its on-screen resolution, run the chain, composite.
        // Never bigger than the screen: layers larger than the screen are mostly
        // off-screen anyway, and same-size buffers get shared between layers.
        let s = self.px_per_unit * o.scale[0].abs().max(o.scale[1].abs()).max(0.01);
        let fw = ((w * s).round() as u32).clamp(1, self.opts.width.max(1));
        let fh = ((h * s).round() as u32).clamp(1, self.opts.height.max(1));
        let base = self.pool.get(gl, fw, fh);
        base.clear(gl, [0.0; 4]);
        let local = util::scale(2.0 / w, -2.0 / h, 1.0);
        self.image_prog_setup(gl, &self.image_prog, &local, [1.0; 4]);
        self.image_prog.fv(gl, "u_uv", &uv);
        Self::bind_textures(gl, &[Some(tex)]);
        gpu::set_blend(gl, "normal");
        self.mesh.draw(gl, &Mesh::quad(w, h, [0.0, 0.0, 1.0, 1.0], [1.0; 4]));
        if let Some(k) = keep {
            self.pool.put(k);
        }

        let result = self.run_effects(gl, i, base, w, h, inp);
        self.scene_rt.bind(gl);
        self.image_prog_setup(gl, &self.image_prog, &mvp, color);
        Self::bind_textures(gl, &[Some(&result.tex)]);
        gpu::set_blend(gl, &blending);
        self.mesh.draw(gl, &Mesh::quad(w, h, [0.0, 0.0, 1.0, 1.0], [1.0; 4]));
        self.pool.put(result);
    }

    /// Render one frame into the currently bound framebuffer (`out_fbo`, None = window).
    pub fn render(&mut self, gl: &Gl, inp: &Inputs, out_fbo: Option<glow::Framebuffer>) {
        let dt = (inp.time - self.last_time).clamp(0.0, 0.25) as f32;
        self.last_time = inp.time;
        // Smooth the mouse for parallax (cameraparallaxdelay).
        let delay = util_num(&self.general, "cameraparallaxdelay", 0.1).max(0.01);
        let k = (dt / delay).min(1.0);
        self.parallax_mouse[0] += (inp.mouse[0] - self.parallax_mouse[0]) * k;
        self.parallax_mouse[1] += (inp.mouse[1] - self.parallax_mouse[1]) * k;
        self.daytime = crate::script::day_fraction();

        // Scripts update object properties.
        if let Some(mut s) = self.scripts.take() {
            s.update(self, gl, inp, dt);
            self.scripts = Some(s);
        }
        // Particles simulate.
        for i in 0..self.objects.len() {
            if let Kind::Particles(ps) = &mut self.objects[i].kind {
                ps.update(dt, inp.time as f32);
            }
        }
        // Text re-rasterizes when its string changed.
        for i in 0..self.objects.len() {
            if let Kind::Text(t) = &mut self.objects[i].kind {
                t.refresh(gl);
            }
        }

        unsafe {
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::SCISSOR_TEST);
        }
        let clear = util::vecn::<3>(self.general.get("clearcolor"), &self.opts.user, [0.0, 0.0, 0.0]);
        self.scene_rt.clear(gl, [clear[0], clear[1], clear[2], 1.0]);
        for i in 0..self.objects.len() {
            if self.is_visible(i) {
                self.draw_object(gl, i, inp);
            }
        }

        let bloom = util_bool(&self.general, "bloom");
        // Output (+ bloom).
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, out_fbo);
            gl.viewport(0, 0, self.opts.width as i32, self.opts.height as i32);
        }
        // Our targets are top-down and the quad puts v=0 at the top: no flip needed.
        let flip = util::identity();
        let quad2 = Mesh::quad(2.0, 2.0, [0.0, 0.0, 1.0, 1.0], [1.0; 4]);
        self.image_prog_setup(gl, &self.blit_prog, &flip, [1.0; 4]);
        Self::bind_textures(gl, &[Some(&self.scene_rt.tex)]);
        gpu::set_blend(gl, "normal");
        self.mesh.draw(gl, &quad2);
        if bloom {
            self.bloom(gl, out_fbo);
        }
    }

    fn bloom(&mut self, gl: &Gl, out_fbo: Option<glow::Framebuffer>) {
        let (w, h) = ((self.opts.width / 4).max(1), (self.opts.height / 4).max(1));
        let a = self.pool.get(gl, w, h);
        let b = self.pool.get(gl, w, h);
        // Offscreen targets are top-down: flip so v=0 stays row 0.
        let id = util::scale(1.0, -1.0, 1.0);
        let quad2 = Mesh::quad(2.0, 2.0, [0.0, 0.0, 1.0, 1.0], [1.0; 4]);
        let threshold = util_num(&self.general, "bloomthreshold", 0.65);
        let strength = util_num(&self.general, "bloomstrength", 2.0);
        let tint = util::vecn::<3>(self.general.get("bloomtint"), &self.opts.user, [1.0, 1.0, 1.0]);
        gpu::set_blend(gl, "normal");
        a.bind(gl);
        self.image_prog_setup(gl, &self.bloom_extract, &id, [1.0; 4]);
        self.bloom_extract.f1(gl, "u_threshold", threshold);
        Self::bind_textures(gl, &[Some(&self.scene_rt.tex)]);
        self.mesh.draw(gl, &quad2);
        for _ in 0..2 {
            for (src, dst, dir) in [(&a, &b, [1.0 / w as f32, 0.0]), (&b, &a, [0.0, 1.0 / h as f32])] {
                dst.bind(gl);
                self.image_prog_setup(gl, &self.bloom_blur, &id, [1.0; 4]);
                self.bloom_blur.fv(gl, "u_dir", &dir);
                Self::bind_textures(gl, &[Some(&src.tex)]);
                self.mesh.draw(gl, &quad2);
            }
        }
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, out_fbo);
            gl.viewport(0, 0, self.opts.width as i32, self.opts.height as i32);
        }
        self.image_prog_setup(gl, &self.bloom_add, &util::identity(), [1.0; 4]);
        self.bloom_add.fv(gl, "u_tint", &tint);
        self.bloom_add.f1(gl, "u_strength", strength * 0.35);
        Self::bind_textures(gl, &[Some(&a.tex)]);
        gpu::set_blend(gl, "additive");
        unsafe { gl.blend_func(glow::ONE, glow::ONE) };
        self.mesh.draw(gl, &quad2);
        self.pool.put(a);
        self.pool.put(b);
    }

    /// The scene reacts to music (audio spectrum shaders or scripts).
    pub fn wants_audio(&self) -> bool {
        self.uses_audio
    }

    /// The scene shows "now playing" info.
    pub fn wants_media(&self) -> bool {
        self.uses_media
    }

    /// GPU memory by resource (debugging / settings page).
    pub fn vram_report(&self) -> Vec<(String, usize)> {
        let mut v: Vec<(String, usize)> = self.textures.iter().map(|(k, t)| (k.clone(), t.bytes)).collect();
        v.push(("scene target".into(), self.scene_rt.tex.bytes));
        v.push(("effect buffers (pool)".into(), self.pool.bytes()));
        v.sort_by(|a, b| b.1.cmp(&a.1));
        v
    }

    /// One line per object (debugging).
    pub fn describe(&self) -> Vec<String> {
        self.objects
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let k = match &o.kind {
                    Kind::Image { tex, .. } => format!("image {}x{}", tex.w, tex.h),
                    Kind::Text(t) => format!("text '{}' tex={}", t.text, t.texture().map(|t| format!("{}x{}", t.w, t.h)).unwrap_or("-".into())),
                    Kind::Particles(p) => format!("particles n={}", p.count()),
                    Kind::Sound(_) => "sound".into(),
                    Kind::Compose => "compose".into(),
                    Kind::Empty => "empty".into(),
                };
                format!("#{} {} [{}] vis={} a={:.2} origin={:?} size={:?} scale={:?} fx={}", o.id, o.name, k, self.is_visible(i), o.alpha, o.origin, o.size, o.scale, o.effects.len())
            })
            .collect()
    }

    /// Sounds in the scene (the host plays them).
    pub fn sounds(&self) -> Vec<crate::script::SoundInfo> {
        self.objects
            .iter()
            .filter_map(|o| match &o.kind {
                Kind::Sound(s) => Some(s.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn read_asset(&self, name: &str) -> Option<Vec<u8>> {
        self.assets.read(name)
    }

    /// Free everything on the GPU.
    pub fn destroy(mut self, gl: &Gl) {
        self.objects.clear();
        self.textures.clear();
        for p in self.programs.values() {
            p.delete(gl);
        }
        for p in [&self.image_prog, &self.blit_prog, &self.bloom_extract, &self.bloom_blur, &self.bloom_add, &self.particle_prog] {
            p.delete(gl);
        }
        self.pool.clear(gl);
        let rt = std::mem::replace(&mut self.scene_rt, Target::new(gl, 1, 1));
        rt.delete(gl);
        unsafe {
            gl.delete_vertex_array(self.mesh.vao);
            gl.delete_buffer(self.mesh.vbo);
        }
    }
}

/// Transform a 2D point by a matrix (to clip space).
fn xform(m: &Mat4, x: f32, y: f32) -> (f32, f32) {
    let px = m[0] * x + m[4] * y + m[12];
    let py = m[1] * x + m[5] * y + m[13];
    let pw = m[3] * x + m[7] * y + m[15];
    (px / pw, py / pw)
}

pub(crate) fn util_bool(g: &Map<String, Value>, k: &str) -> bool {
    util::boolean(g.get(k), &Map::new(), false)
}

pub(crate) fn util_num(g: &Map<String, Value>, k: &str, d: f32) -> f32 {
    util::num(g.get(k), &Map::new(), d)
}
