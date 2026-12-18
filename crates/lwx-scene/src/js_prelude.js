// LiveWallX SceneScript runtime: the Wallpaper Engine scripting API in plain JS.
// Rust talks to it through __lwx_init(json), __lwx_add(...), __lwx_tick(json) and
// __lwx_event(json); changed layer properties come back as JSON.
'use strict';
(function (G) {
  var log = function () { try { __lwx_log(Array.prototype.map.call(arguments, function (a) { return typeof a === 'object' ? JSON.stringify(a) : String(a); }).join(' ')); } catch (e) {} };
  G.console = { log: log, info: log, warn: log, error: log, debug: function () {} };

  // ---------------------------------------------------------------- vectors
  function num(v, d) { return typeof v === 'number' && isFinite(v) ? v : d; }
  class Vec2 {
    constructor(x, y) {
      if (x && typeof x === 'object') { y = x.y; x = x.x; }
      else if (typeof x === 'string') { var p = x.split(' ').map(Number); x = p[0]; y = p[1]; }
      this.x = num(x, 0); this.y = num(y === undefined && typeof x === 'number' ? x : y, 0);
    }
    copy() { return new Vec2(this.x, this.y); }
    add(o) { return typeof o === 'number' ? new Vec2(this.x + o, this.y + o) : new Vec2(this.x + o.x, this.y + o.y); }
    subtract(o) { return typeof o === 'number' ? new Vec2(this.x - o, this.y - o) : new Vec2(this.x - o.x, this.y - o.y); }
    multiply(o) { return typeof o === 'number' ? new Vec2(this.x * o, this.y * o) : new Vec2(this.x * o.x, this.y * o.y); }
    divide(o) { return typeof o === 'number' ? new Vec2(this.x / o, this.y / o) : new Vec2(this.x / o.x, this.y / o.y); }
    length() { return Math.sqrt(this.x * this.x + this.y * this.y); }
    lengthSqr() { return this.x * this.x + this.y * this.y; }
    normalize() { var l = this.length() || 1; return new Vec2(this.x / l, this.y / l); }
    dot(o) { return this.x * o.x + this.y * o.y; }
    distance(o) { return this.subtract(o).length(); }
    mix(o, t) { return new Vec2(this.x + (o.x - this.x) * t, this.y + (o.y - this.y) * t); }
    abs() { return new Vec2(Math.abs(this.x), Math.abs(this.y)); }
    equals(o) { return o && this.x === o.x && this.y === o.y; }
    toString() { return this.x + ' ' + this.y; }
  }
  class Vec3 {
    constructor(x, y, z) {
      if (x && typeof x === 'object') { z = x.z; y = x.y; x = x.x; }
      else if (typeof x === 'string') { var p = x.split(' ').map(Number); x = p[0]; y = p[1]; z = p[2]; }
      else if (typeof x === 'number' && y === undefined) { y = x; z = x; }
      this.x = num(x, 0); this.y = num(y, 0); this.z = num(z, 0);
    }
    copy() { return new Vec3(this.x, this.y, this.z); }
    add(o) { return typeof o === 'number' ? new Vec3(this.x + o, this.y + o, this.z + o) : new Vec3(this.x + o.x, this.y + o.y, this.z + num(o.z, 0)); }
    subtract(o) { return typeof o === 'number' ? new Vec3(this.x - o, this.y - o, this.z - o) : new Vec3(this.x - o.x, this.y - o.y, this.z - num(o.z, 0)); }
    multiply(o) { return typeof o === 'number' ? new Vec3(this.x * o, this.y * o, this.z * o) : new Vec3(this.x * o.x, this.y * o.y, this.z * num(o.z, 1)); }
    divide(o) { return typeof o === 'number' ? new Vec3(this.x / o, this.y / o, this.z / o) : new Vec3(this.x / o.x, this.y / o.y, this.z / num(o.z, 1)); }
    length() { return Math.sqrt(this.x * this.x + this.y * this.y + this.z * this.z); }
    lengthSqr() { return this.x * this.x + this.y * this.y + this.z * this.z; }
    normalize() { var l = this.length() || 1; return new Vec3(this.x / l, this.y / l, this.z / l); }
    dot(o) { return this.x * o.x + this.y * o.y + this.z * num(o.z, 0); }
    cross(o) { return new Vec3(this.y * o.z - this.z * o.y, this.z * o.x - this.x * o.z, this.x * o.y - this.y * o.x); }
    distance(o) { return this.subtract(o).length(); }
    mix(o, t) { return new Vec3(this.x + (o.x - this.x) * t, this.y + (o.y - this.y) * t, this.z + (num(o.z, 0) - this.z) * t); }
    abs() { return new Vec3(Math.abs(this.x), Math.abs(this.y), Math.abs(this.z)); }
    equals(o) { return o && this.x === o.x && this.y === o.y && this.z === o.z; }
    toString() { return this.x + ' ' + this.y + ' ' + this.z; }
  }
  class Vec4 extends Vec3 {
    constructor(x, y, z, w) { super(x, y, z); this.w = num(x && typeof x === 'object' ? x.w : w, 0); }
    copy() { return new Vec4(this.x, this.y, this.z, this.w); }
    toString() { return this.x + ' ' + this.y + ' ' + this.z + ' ' + this.w; }
  }
  G.Vec2 = Vec2; G.Vec3 = Vec3; G.Vec4 = Vec4;

  var WEMath = {
    PI: Math.PI, deg2rad: Math.PI / 180, rad2deg: 180 / Math.PI,
    lerp: function (a, b, t) { return a + (b - a) * t; },
    mix: function (a, b, t) { return a + (b - a) * t; },
    clamp: function (v, a, b) { return Math.min(Math.max(v, a), b); },
    smoothStep: function (a, b, v) { var t = Math.min(Math.max((v - a) / (b - a), 0), 1); return t * t * (3 - 2 * t); },
    smoothstep: function (a, b, v) { return WEMath.smoothStep(a, b, v); },
    fract: function (v) { return v - Math.floor(v); },
    sign: Math.sign
  };
  var WEVector = {
    angleVector2: function (deg) { var r = deg * Math.PI / 180; return new Vec2(Math.cos(r), Math.sin(r)); },
    vectorAngle2: function (v) { return Math.atan2(v.y, v.x) * 180 / Math.PI; }
  };
  function hsv2rgb(c) {
    var h = c.x, s = c.y, v = c.z, i = Math.floor(h * 6), f = h * 6 - i, p = v * (1 - s), q = v * (1 - f * s), t = v * (1 - (1 - f) * s);
    var r = [[v, t, p], [q, v, p], [p, v, t], [p, q, v], [t, p, v], [v, p, q]][((i % 6) + 6) % 6];
    return new Vec3(r[0], r[1], r[2]);
  }
  function rgb2hsv(c) {
    var r = c.x, g = c.y, b = c.z, mx = Math.max(r, g, b), mn = Math.min(r, g, b), d = mx - mn, h = 0;
    if (d) { h = mx === r ? ((g - b) / d) % 6 : mx === g ? (b - r) / d + 2 : (r - g) / d + 4; h /= 6; if (h < 0) h += 1; }
    return new Vec3(h, mx ? d / mx : 0, mx);
  }
  var WEColor = {
    hsv2rgb: hsv2rgb, rgb2hsv: rgb2hsv,
    normalizeColor: function (c) { return new Vec3(c.x / 255, c.y / 255, c.z / 255); },
    expandColor: function (c) { return new Vec3(c.x * 255, c.y * 255, c.z * 255); }
  };
  G.WEMath = WEMath; G.WEVector = WEVector; G.WEColor = WEColor;

  // ---------------------------------------------------------------- engine
  var timers = [], timerId = 1;
  G.setTimeout = function (fn, ms) { var id = timerId++; timers.push({ id: id, fn: fn, at: engine.runtime + (ms || 0) / 1000, every: 0 }); return id; };
  G.setInterval = function (fn, ms) { var id = timerId++; var s = Math.max((ms || 0) / 1000, 0.001); timers.push({ id: id, fn: fn, at: engine.runtime + s, every: s }); return id; };
  G.clearTimeout = G.clearInterval = function (id) { timers = timers.filter(function (t) { return t.id !== id; }); };

  var audioBuffers = [];
  var engine = {
    frametime: 0, runtime: 0, timeOfDay: 0.5, userProperties: {},
    screenResolution: new Vec2(1920, 1080), canvasSize: new Vec2(1920, 1080),
    isDesktopDevice: function () { return true; }, isMobileDevice: function () { return false; },
    isWallpaper: function () { return true; }, isScreensaver: function () { return false; },
    isRunningInEditor: function () { return false; },
    registerAudioBuffers: function (res) {
      res = res || 64;
      var b = { resolution: res, left: new Float32Array(res), right: new Float32Array(res), average: new Float32Array(res) };
      audioBuffers.push(b); __lwx_flags.audio = true; return b;
    },
    openUserShortcut: function () {}, setTimeout: G.setTimeout, setInterval: G.setInterval
  };
  G.engine = engine;
  var input = { cursorWorldPosition: new Vec3(0, 0, 0), cursorScreenPosition: new Vec2(0, 0), cursorLeftDown: false };
  G.input = input;
  G.shared = {};
  var ls = {}, lsDirty = false;
  G.localStorage = {
    get: function (k) { return ls[k]; }, set: function (k, v) { ls[k] = v; lsDirty = true; },
    delete: function (k) { delete ls[k]; lsDirty = true; }, remove: function (k) { delete ls[k]; lsDirty = true; },
    clear: function () { ls = {}; lsDirty = true; }
  };
  var __lwx_flags = { audio: false, media: false };
  G.MediaPlaybackEvent = { PLAYBACK_STOPPED: 0, PLAYBACK_PLAYING: 1, PLAYBACK_PAUSED: 2 };

  // ---------------------------------------------------------------- layers
  var layers = [], byId = {}, byName = {}, changed = {};
  var VEC_PROPS = { origin: 1, scale: 1, angles: 1, color: 1, size: 2 };
  function mark(l, k) { (changed[l.__id] || (changed[l.__id] = {}))[k] = true; }
  function makeLayer(d) {
    var st = {
      origin: new Vec3(d.origin), scale: new Vec3(d.scale), angles: new Vec3(d.angles), color: new Vec3(d.color),
      size: new Vec2(d.size), alpha: d.alpha, visible: d.visible, text: d.text, rate: 1, frame: 0, playing: true
    };
    var l = { __id: d.id, __st: st, name: d.name, __parent: d.parent, __init: d.init, __effects: d.effects || [], __frames: d.frames || 0, __kind: d.kind };
    Object.keys(st).forEach(function (k) {
      Object.defineProperty(l, k, {
        enumerable: true,
        get: function () { var v = st[k]; return VEC_PROPS[k] === 1 ? new Vec3(v) : VEC_PROPS[k] === 2 ? new Vec2(v) : v; },
        set: function (v) {
          if (VEC_PROPS[k] === 1) v = new Vec3(v); else if (VEC_PROPS[k] === 2) v = new Vec2(v);
          else if (k === 'alpha') v = Number(v); else if (k === 'visible') v = !!v; else if (k === 'text') v = v === undefined || v === null ? '' : String(v);
          st[k] = v; mark(l, k);
        }
      });
    });
    l.getParent = function () { return l.__parent != null ? byId[l.__parent] || null : null; };
    l.getChildren = function () { return layers.filter(function (x) { return x.__parent === l.__id; }); };
    l.getEffect = function (n) {
      var list = l.__effects, e = typeof n === 'number' ? list[n] : list.filter(function (x) { return x.name === n || x.file === n; })[0];
      if (!e) return null;
      return {
        get visible() { return e.visible; },
        set visible(v) { e.visible = !!v; mark(l, 'effects'); },
        getMaterial: function () { return { setValue: function () {}, getValue: function () {} }; },
        setValue: function () {}, name: e.name
      };
    };
    l.getEffectCount = function () { return l.__effects.length; };
    l.getTextureAnimation = function () {
      return {
        get rate() { return st.rate; }, set rate(v) { st.rate = Number(v); mark(l, 'rate'); },
        get frameCount() { return l.__frames; },
        getFrame: function () { return st.frame; }, setFrame: function (f) { st.frame = f | 0; mark(l, 'frame'); },
        play: function () { st.playing = true; mark(l, 'playing'); }, pause: function () { st.playing = false; mark(l, 'playing'); },
        stop: function () { st.playing = false; st.frame = 0; mark(l, 'playing'); mark(l, 'frame'); },
        isPlaying: function () { return st.playing; }
      };
    };
    l.getAnimation = function () { return null; };
    l.getLayerIndex = function () { return layers.indexOf(l); };
    l.getVideoTexture = function () { return null; };
    return l;
  }
  var thisScene = {
    getLayer: function (n) { return typeof n === 'number' ? layers[n] || null : byName[n] || null; },
    enumerateLayers: function () { return layers.slice(); },
    getLayerCount: function () { return layers.length; },
    getLayerIndex: function (l) { return layers.indexOf(l); },
    getInitialLayerConfig: function (l) { return l && l.__init ? JSON.parse(JSON.stringify(l.__init)) : null; },
    createLayer: function () { console.log('createLayer is not supported'); return null; },
    destroyLayer: function () {}, sortLayer: function () {},
    clearColor: new Vec3(0, 0, 0), bloomStrength: 1, bloomThreshold: 0.65
  };
  G.thisScene = thisScene;

  // ---------------------------------------------------------------- scripts
  var scripts = [];
  function propsBuilder(over) {
    var res = {};
    var b = {};
    function add(o) { if (o && o.name) res[o.name] = over && Object.prototype.hasOwnProperty.call(over, o.name) ? over[o.name] : o.value; return b; }
    ['addCheckbox', 'addSlider', 'addCombo', 'addText', 'addTextInput', 'addColor', 'addFile', 'addDirectory', 'addSound'].forEach(function (n) { b[n] = add; });
    b.finish = function () { return res; };
    return b;
  }

  G.__lwx_init = function (json) {
    var d = JSON.parse(json);
    d.layers.forEach(function (ld) { var l = makeLayer(ld); layers.push(l); byId[ld.id] = l; if (!byName[ld.name]) byName[ld.name] = l; });
    engine.userProperties = d.user || {};
    ls = d.storage || {};
  };

  // Register a script. `factory` was built by Rust from the script source.
  G.__lwx_add = function (layerId, prop, factory, overJson) {
    var layer = byId[layerId] || null;
    var over = overJson ? JSON.parse(overJson) : {};
    var api;
    try {
      api = factory(layer, layer, function () { return propsBuilder(over); });
    } catch (e) { console.log('script error (' + (layer && layer.name) + '.' + prop + '): ' + e); return; }
    var s = { layer: layer, prop: prop, api: api, dead: false };
    scripts.push(s);
    if (api.mediaPropertiesChanged || api.mediaPlaybackChanged || api.mediaThumbnailChanged || api.mediaTimelineChanged || api.mediaStatusChanged) __lwx_flags.media = true;
  };

  function call(s, fn, arg) {
    if (s.dead || typeof s.api[fn] !== 'function') return undefined;
    try { return s.api[fn](arg); }
    catch (e) { console.log('script error (' + (s.layer && s.layer.name) + '.' + s.prop + '.' + fn + '): ' + e + (e && e.stack ? ' ' + e.stack : '')); s.dead = fn === 'update' || fn === 'init'; }
  }

  function runProp(s, fn) {
    if (!s.layer || !s.prop || s.prop === '__events') { call(s, fn, undefined); return; }
    var cur = s.layer[s.prop];
    var r = call(s, fn, cur);
    if (r !== undefined && !s.dead) s.layer[s.prop] = r;
  }

  var started = false;
  G.__lwx_tick = function (json) {
    var d = JSON.parse(json);
    engine.frametime = d.dt; engine.runtime = d.time; engine.timeOfDay = d.day;
    engine.screenResolution = new Vec2(d.sw, d.sh); engine.canvasSize = new Vec2(d.cw, d.ch);
    input.cursorWorldPosition = new Vec3(d.cx, d.cy, 0); input.cursorScreenPosition = new Vec2(d.mx, d.my); input.cursorLeftDown = d.down;
    if (d.audio) audioBuffers.forEach(function (b) {
      for (var i = 0; i < b.resolution; i++) {
        var k = Math.floor(i * 64 / b.resolution);
        b.left[i] = d.audio[k]; b.right[i] = d.audio[64 + k]; b.average[i] = (d.audio[k] + d.audio[64 + k]) / 2;
      }
    });
    if (!started) { started = true; scripts.forEach(function (s) { runProp(s, 'init'); }); }
    var due = timers.filter(function (t) { return t.at <= engine.runtime; });
    due.forEach(function (t) {
      try { t.fn(); } catch (e) { console.log('timer error: ' + e); }
      if (t.every) t.at += t.every; else timers = timers.filter(function (x) { return x !== t; });
    });
    scripts.forEach(function (s) { runProp(s, 'update'); });
    return flush();
  };

  // Events: cursor (with the ids of layers under the cursor), media, user properties.
  G.__lwx_event = function (json) {
    var e = JSON.parse(json);
    var hit = e.hits || [];
    scripts.forEach(function (s) {
      if (e.kind.indexOf('cursor') === 0) {
        if (!s.layer || hit.indexOf(s.layer.__id) < 0) return;
        var ev = { worldPosition: new Vec3(e.cx, e.cy, 0), screenPosition: new Vec2(e.mx, e.my) };
        call(s, e.kind, ev);
      } else if (e.kind === 'applyUserProperties') {
        call(s, 'applyUserProperties', e.data);
      } else if (e.kind === 'mediaThumbnailChanged') {
        var t = e.data, ev2 = {};
        ['primaryColor', 'secondaryColor', 'tertiaryColor', 'textColor', 'highContrastColor'].forEach(function (k) { ev2[k] = new Vec3(t[k] || [0, 0, 0]); });
        call(s, e.kind, ev2);
      } else {
        call(s, e.kind, e.data);
      }
    });
    if (e.kind === 'applyUserProperties') { for (var k in e.data) engine.userProperties[k] = e.data[k]; }
    return flush();
  };

  function flush() {
    var out = [];
    for (var id in changed) {
      var l = byId[id], c = changed[id], p = {};
      for (var k in c) {
        if (k === 'effects') p.effects = l.__effects.map(function (e) { return e.visible; });
        else if (VEC_PROPS[k]) { var v = l.__st[k]; p[k] = [v.x, v.y, v.z === undefined ? 0 : v.z]; }
        else p[k] = l.__st[k];
      }
      out.push({ id: Number(id), p: p });
    }
    changed = {};
    var r = { layers: out, flags: __lwx_flags };
    if (lsDirty) { lsDirty = false; r.storage = ls; }
    return JSON.stringify(r);
  }
})(globalThis);
