// LiveWallX scene runtime.
// Renders scenes made in the LiveWallX editor (scene.lwx.json) on a 2D canvas:
// image / video / text / clock layers, particles, audio bars and effects
// (parallax, shake, sway, spin, pulse to music, water wave, blur, glow, tint).
// Uses the Wallpaper Engine-style API provided by the LiveWallX engine for
// audio, pause and FPS limiting.
(function () {
  'use strict';
  var BASE = '/__content/';
  var canvas = document.getElementById('c');
  var ctx = canvas.getContext('2d');
  var scene = null, sceneText = '', assets = {}, layersState = [];
  var W = 0, H = 0, DPR = 1;
  var mouse = { x: 0.5, y: 0.5, sx: 0.5, sy: 0.5, down: false };
  var audio = new Array(128).fill(0);
  var bands = { bass: 0, mid: 0, treble: 0, all: 0 };
  var t0 = performance.now(), last = t0;

  function resize() {
    DPR = window.devicePixelRatio || 1;
    W = Math.max(1, Math.round(window.innerWidth * DPR));
    H = Math.max(1, Math.round(window.innerHeight * DPR));
    canvas.width = W; canvas.height = H;
    layersState.forEach(function (s) { if (s.particles) s.particles = null; });
  }
  window.addEventListener('resize', resize);
  resize();

  document.addEventListener('mousemove', function (e) { mouse.x = e.clientX / window.innerWidth; mouse.y = e.clientY / window.innerHeight; });
  document.addEventListener('mousedown', function () { mouse.down = true; });
  document.addEventListener('mouseup', function () { mouse.down = false; });

  if (window.wallpaperRegisterAudioListener) {
    window.wallpaperRegisterAudioListener(function (a) { audio = a; });
  }

  function avg(from, to) {
    var s = 0, n = 0;
    for (var i = from; i < to; i++) { s += (audio[i] || 0) + (audio[i + 64] || 0); n += 2; }
    return n ? s / n : 0;
  }

  // ---------------------------------------------------------------- loading
  function load() {
    fetch(BASE + 'scene.lwx.json', { cache: 'no-store' }).then(function (r) { return r.text(); }).then(function (txt) {
      if (txt === sceneText) return;
      sceneText = txt;
      var s;
      try { s = JSON.parse(txt); } catch (e) { return; }
      apply(s);
    }).catch(function () {});
  }

  function asset(src, type) {
    if (!src) return null;
    var key = type + ':' + src;
    if (assets[key]) return assets[key];
    var el;
    if (type === 'video') {
      el = document.createElement('video');
      el.muted = true; el.loop = true; el.playsInline = true; el.autoplay = true;
      el.src = BASE + src;
      el.play().catch(function () {});
    } else {
      el = new Image();
      el.src = BASE + src;
    }
    assets[key] = el;
    return el;
  }

  function apply(s) {
    scene = s;
    scene.layers = scene.layers || [];
    var used = {};
    layersState = scene.layers.map(function (l, i) {
      var st = { particles: null, phase: Math.random() * 1000, rot: 0 };
      if (l.type === 'image' || l.type === 'video') {
        st.el = asset(l.src, l.type);
        used[l.type + ':' + l.src] = true;
      }
      return st;
    });
    // Free assets no longer used.
    Object.keys(assets).forEach(function (k) {
      if (!used[k]) { var el = assets[k]; if (el.pause) { el.pause(); el.removeAttribute('src'); el.load(); } delete assets[k]; }
    });
  }

  load();
  setInterval(load, 2000); // pick up edits from the editor

  // ---------------------------------------------------------------- helpers
  function num(v, d) { return typeof v === 'number' && isFinite(v) ? v : d; }
  function eff(l, name) { return (l.effects && l.effects[name]) || null; }
  function bandValue(name) { return bands[name || 'bass'] || 0; }
  function noise(t, seed) { return Math.sin(t * 1.7 + seed) * 0.5 + Math.sin(t * 2.9 + seed * 1.3) * 0.3 + Math.sin(t * 5.3 + seed * 0.7) * 0.2; }

  // Layer transform: position (0..1), scale, rotation + animated effects.
  function transform(l, st, t, w, h) {
    var x = num(l.x, 0.5) * W, y = num(l.y, 0.5) * H;
    var scale = num(l.scale, 1), rot = num(l.rotation, 0) * Math.PI / 180;
    var p = eff(l, 'parallax');
    if (p && p.amount) {
      x += (mouse.sx - 0.5) * W * p.amount * (p.invert ? 1 : -1);
      y += (mouse.sy - 0.5) * H * p.amount * (p.invert ? 1 : -1);
    }
    var sh = eff(l, 'shake');
    if (sh && sh.amount) {
      var sp = num(sh.speed, 1);
      x += noise(t * sp, st.phase) * sh.amount * W * 0.01;
      y += noise(t * sp, st.phase + 99) * sh.amount * H * 0.01;
    }
    var sw = eff(l, 'sway');
    if (sw && sw.amount) rot += Math.sin(t * num(sw.speed, 1) + st.phase) * sw.amount * Math.PI / 180;
    var spin = eff(l, 'spin');
    if (spin && spin.speed) { st.rot += spin.speed * Math.PI / 180 * dtGlobal; rot += st.rot; }
    var fl = eff(l, 'float');
    if (fl && fl.amount) y += Math.sin(t * num(fl.speed, 1) + st.phase) * fl.amount * H * 0.01;
    var pu = eff(l, 'pulse');
    if (pu && pu.amount) scale *= 1 + bandValue(pu.band) * pu.amount;
    var br = eff(l, 'breathe');
    if (br && br.amount) scale *= 1 + Math.sin(t * num(br.speed, 1) + st.phase) * br.amount * 0.05;
    return { x: x, y: y, scale: scale, rot: rot };
  }

  function filterOf(l) {
    var f = [];
    var b = eff(l, 'blur'); if (b && b.amount) f.push('blur(' + (b.amount * DPR) + 'px)');
    var h = eff(l, 'hue'); if (h && (h.shift || h.cycle)) f.push('hue-rotate(' + ((h.shift || 0) + (h.cycle ? (performance.now() / 1000 * h.cycle) % 360 : 0)) + 'deg)');
    var c = eff(l, 'color');
    if (c) {
      if (c.brightness) f.push('brightness(' + (1 + c.brightness / 100) + ')');
      if (c.contrast) f.push('contrast(' + (1 + c.contrast / 100) + ')');
      if (c.saturation) f.push('saturate(' + (1 + c.saturation / 100) + ')');
    }
    return f.length ? f.join(' ') : 'none';
  }

  function withLayer(l, st, t, w, h, draw) {
    var tr = transform(l, st, t, w, h);
    ctx.save();
    ctx.globalAlpha = Math.max(0, Math.min(1, num(l.opacity, 1)));
    var aud = eff(l, 'audio_opacity');
    if (aud && aud.amount) ctx.globalAlpha *= Math.min(1, (1 - aud.amount) + bandValue(aud.band) * aud.amount * 2);
    ctx.globalCompositeOperation = l.blend && l.blend !== 'normal' ? l.blend : 'source-over';
    ctx.filter = filterOf(l);
    var g = eff(l, 'glow');
    if (g && g.amount) { ctx.shadowColor = g.color || '#ffffff'; ctx.shadowBlur = g.amount * DPR * (1 + (g.audio ? bandValue('bass') * 2 : 0)); }
    ctx.translate(tr.x, tr.y);
    ctx.rotate(tr.rot);
    ctx.scale(tr.scale * (l.mirror ? -1 : 1), tr.scale);
    draw();
    ctx.restore();
  }

  // ---------------------------------------------------------------- layers
  function mediaSize(el) {
    if (!el) return null;
    var w = el.videoWidth || el.naturalWidth, h = el.videoHeight || el.naturalHeight;
    return w && h ? [w, h] : null;
  }

  function drawMedia(l, st, t) {
    var el = st.el, sz = mediaSize(el);
    if (!sz) return;
    var fit = l.fit || 'cover', w, h;
    if (fit === 'cover') { var k = Math.max(W / sz[0], H / sz[1]); w = sz[0] * k; h = sz[1] * k; }
    else if (fit === 'contain') { var k2 = Math.min(W / sz[0], H / sz[1]); w = sz[0] * k2; h = sz[1] * k2; }
    else if (fit === 'stretch') { w = W; h = H; }
    else { w = sz[0] * DPR * num(l.size, 1); h = sz[1] * DPR * num(l.size, 1); }
    // Parallax needs a little extra margin so edges don't show.
    var p = eff(l, 'parallax'); if (p && p.amount && fit === 'cover') { var m = 1 + Math.abs(p.amount) * 2.2; w *= m; h *= m; }
    withLayer(l, st, t, w, h, function () {
      var wv = eff(l, 'water');
      if (wv && wv.amount) {
        // Wave distortion: draw in horizontal strips with a sine offset.
        var strips = 60, sh = h / strips, sy = sz[1] / strips, sp = num(wv.speed, 1);
        for (var i = 0; i < strips; i++) {
          var off = Math.sin(t * sp * 2 + i * 0.35) * wv.amount * DPR * 4;
          ctx.drawImage(el, 0, i * sy, sz[0], sy + 1, -w / 2 + off, -h / 2 + i * sh, w, sh + 1);
        }
      } else {
        ctx.drawImage(el, -w / 2, -h / 2, w, h);
      }
    });
  }

  function pad(n) { return (n < 10 ? '0' : '') + n; }
  function clockText(l) {
    var d = new Date(), h = d.getHours(), fmt = l.format || 'HH:mm';
    var h12 = h % 12 || 12;
    var out = fmt.replace('HH', pad(h)).replace('hh', pad(h12)).replace('h', String(h12)).replace('mm', pad(d.getMinutes())).replace('ss', pad(d.getSeconds())).replace('A', h < 12 ? 'AM' : 'PM');
    return out;
  }
  var DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
  var MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

  // Text: first line at full size, following lines smaller when `subScale` is set (clock date).
  function drawText(l, st, t, text, subScale) {
    var size = num(l.size, 64) * DPR;
    var family = (l.font ? '"' + l.font + '", ' : '') + '"Segoe UI", sans-serif';
    var lines = String(text).split('\n');
    var sizes = lines.map(function (_, i) { return i === 0 || !subScale ? size : size * subScale; });
    var w = 0, h = 0;
    lines.forEach(function (s, i) { ctx.font = (l.weight || '600') + ' ' + sizes[i] + 'px ' + family; w = Math.max(w, ctx.measureText(s).width); h += sizes[i] * 1.2; });
    withLayer(l, st, t, w, h, function () {
      ctx.textAlign = l.align || 'center';
      ctx.textBaseline = 'middle';
      if (l.shadow) { ctx.shadowColor = 'rgba(0,0,0,0.6)'; ctx.shadowBlur = 12 * DPR; ctx.shadowOffsetY = 2 * DPR; }
      ctx.fillStyle = l.color || '#ffffff';
      var y = -h / 2;
      lines.forEach(function (s, i) {
        ctx.font = (l.weight || '600') + ' ' + sizes[i] + 'px ' + family;
        y += sizes[i] * 0.6;
        ctx.fillText(s, 0, y);
        y += sizes[i] * 0.6;
      });
    });
  }

  // Particles ---------------------------------------------------------------
  var PRESETS = {
    snow:      { dir: 90,  spread: 25, speed: 40,  size: 3,   color: '#ffffff', sway: 1, shape: 'circle', twinkle: false },
    rain:      { dir: 100, spread: 3,  speed: 900, size: 1.2, color: '#a8c8ff', sway: 0, shape: 'line',   twinkle: false },
    fireflies: { dir: 0,   spread: 360, speed: 15, size: 2.5, color: '#ffe680', sway: 2, shape: 'glow',   twinkle: true },
    dust:      { dir: 0,   spread: 360, speed: 8,  size: 1.5, color: '#ffffff', sway: 1, shape: 'circle', twinkle: true },
    sparkle:   { dir: 270, spread: 40, speed: 30,  size: 2,   color: '#ffffff', sway: 0, shape: 'star',   twinkle: true },
    bubbles:   { dir: 270, spread: 15, speed: 60,  size: 6,   color: '#bfe8ff', sway: 1.5, shape: 'ring', twinkle: false },
    stars:     { dir: 0,   spread: 0,  speed: 0,   size: 1.6, color: '#ffffff', sway: 0, shape: 'glow',   twinkle: true },
    sakura:    { dir: 75,  spread: 30, speed: 50,  size: 5,   color: '#ffb7c5', sway: 2, shape: 'petal',  twinkle: false },
    embers:    { dir: 270, spread: 35, speed: 50,  size: 2,   color: '#ff8a3d', sway: 1.5, shape: 'glow', twinkle: true },
    confetti:  { dir: 90,  spread: 40, speed: 120, size: 5,   color: 'rainbow', sway: 2, shape: 'rect',   twinkle: false }
  };
  var RAINBOW = ['#ff5c7c', '#ffd25c', '#5cffa1', '#5cc8ff', '#a45cff', '#ff8a3d'];

  function newParticle(o, initial) {
    var ang = (o.dir + (Math.random() - 0.5) * o.spread) * Math.PI / 180;
    var sp = o.speed * (0.6 + Math.random() * 0.8) * DPR;
    var p = {
      x: Math.random() * W, y: Math.random() * H,
      vx: Math.cos(ang) * sp, vy: Math.sin(ang) * sp,
      s: o.size * (0.5 + Math.random()) * DPR,
      a: 0.4 + Math.random() * 0.6, ph: Math.random() * 100, rot: Math.random() * 6.28,
      c: o.color === 'rainbow' ? RAINBOW[(Math.random() * RAINBOW.length) | 0] : o.color
    };
    if (!initial && o.speed > 0) {
      // Respawn just outside the edge the particles come from.
      if (Math.abs(p.vy) >= Math.abs(p.vx)) p.y = p.vy > 0 ? -10 : H + 10; else p.x = p.vx > 0 ? -10 : W + 10;
    }
    return p;
  }

  function drawParticles(l, st, t, dt) {
    var pre = PRESETS[l.preset] || PRESETS.snow;
    var o = {
      dir: num(l.direction, pre.dir), spread: num(l.spread, pre.spread),
      speed: pre.speed * num(l.speed, 1), size: pre.size * num(l.size, 1),
      color: l.color || pre.color, sway: pre.sway, shape: pre.shape,
      twinkle: l.twinkle !== undefined ? l.twinkle : pre.twinkle
    };
    var count = Math.max(0, Math.min(3000, num(l.count, 150) | 0));
    if (!st.particles || st.count !== count || st.preset !== l.preset) {
      st.particles = []; st.count = count; st.preset = l.preset;
      for (var i = 0; i < count; i++) st.particles.push(newParticle(o, true));
    }
    var boost = 1 + bandValue(l.audio_band) * num(l.audio, 0) * 3;
    var repel = l.mouse_repel, mx = mouse.sx * W, my = mouse.sy * H, R = 140 * DPR;
    ctx.save();
    ctx.globalAlpha = num(l.opacity, 1);
    ctx.globalCompositeOperation = o.shape === 'glow' ? 'lighter' : (l.blend && l.blend !== 'normal' ? l.blend : 'source-over');
    for (var j = 0; j < st.particles.length; j++) {
      var p = st.particles[j];
      var swayX = o.sway ? Math.sin(t * 1.3 + p.ph) * o.sway * 15 * DPR : 0;
      p.x += (p.vx * boost + swayX) * dt;
      p.y += p.vy * boost * dt;
      if (o.spread >= 360 && o.speed > 0) { p.vx += (Math.random() - 0.5) * 20 * DPR * dt; p.vy += (Math.random() - 0.5) * 20 * DPR * dt; }
      if (repel) {
        var dx = p.x - mx, dy = p.y - my, d2 = dx * dx + dy * dy;
        if (d2 < R * R && d2 > 1) { var d = Math.sqrt(d2), f = (1 - d / R) * 600 * DPR * dt; p.x += dx / d * f; p.y += dy / d * f; }
      }
      if (p.x < -40 || p.x > W + 40 || p.y < -40 || p.y > H + 40) { st.particles[j] = newParticle(o, o.spread >= 360 || o.speed === 0); continue; }
      var a = p.a * (o.twinkle ? 0.55 + 0.45 * Math.sin(t * 2.5 + p.ph) : 1);
      ctx.globalAlpha = a * num(l.opacity, 1);
      ctx.fillStyle = p.c; ctx.strokeStyle = p.c;
      var s = p.s * (1 + bandValue(l.audio_band) * num(l.audio, 0));
      switch (o.shape) {
        case 'line':
          ctx.lineWidth = s; ctx.beginPath(); ctx.moveTo(p.x, p.y);
          ctx.lineTo(p.x - p.vx * 0.03, p.y - p.vy * 0.03); ctx.stroke(); break;
        case 'glow':
          var g = ctx.createRadialGradient(p.x, p.y, 0, p.x, p.y, s * 4);
          g.addColorStop(0, p.c); g.addColorStop(1, 'rgba(0,0,0,0)');
          ctx.fillStyle = g; ctx.fillRect(p.x - s * 4, p.y - s * 4, s * 8, s * 8); break;
        case 'ring':
          ctx.lineWidth = Math.max(1, s * 0.15); ctx.beginPath(); ctx.arc(p.x, p.y, s, 0, 6.283); ctx.stroke(); break;
        case 'star':
          ctx.fillRect(p.x - s * 1.5, p.y - s * 0.2, s * 3, s * 0.4); ctx.fillRect(p.x - s * 0.2, p.y - s * 1.5, s * 0.4, s * 3); break;
        case 'petal':
          p.rot += dt * 1.5; ctx.save(); ctx.translate(p.x, p.y); ctx.rotate(p.rot);
          ctx.beginPath(); ctx.ellipse(0, 0, s, s * 0.55, 0, 0, 6.283); ctx.fill(); ctx.restore(); break;
        case 'rect':
          p.rot += dt * 3; ctx.save(); ctx.translate(p.x, p.y); ctx.rotate(p.rot);
          ctx.fillRect(-s / 2, -s / 4, s, s / 2); ctx.restore(); break;
        default:
          ctx.beginPath(); ctx.arc(p.x, p.y, s, 0, 6.283); ctx.fill();
      }
    }
    ctx.restore();
  }

  function drawBars(l, st, t) {
    var n = Math.max(8, Math.min(64, num(l.bars, 64) | 0));
    var maxH = num(l.height, 0.25) * H, y = num(l.y, 0.92) * H;
    var width = num(l.width, 0.8) * W, x0 = num(l.x, 0.5) * W - width / 2;
    var style = l.style || 'bars', col = l.color || '#7c5cff';
    ctx.save();
    ctx.globalAlpha = num(l.opacity, 1);
    ctx.fillStyle = col; ctx.strokeStyle = col;
    var g = eff(l, 'glow'); if (g && g.amount) { ctx.shadowColor = g.color || col; ctx.shadowBlur = g.amount * DPR; }
    var vals = [];
    for (var i = 0; i < n; i++) {
      var k = Math.floor(i / n * 64);
      vals.push(((audio[k] || 0) + (audio[k + 64] || 0)) / 2);
    }
    if (style === 'circle') {
      var cx = num(l.x, 0.5) * W, cy = num(l.y, 0.5) * H, r = num(l.radius, 0.12) * Math.min(W, H);
      ctx.lineWidth = Math.max(2, (6.283 * r / n) * 0.5);
      ctx.lineCap = 'round';
      for (var j = 0; j < n; j++) {
        var a = j / n * 6.283 - 1.5708, len = vals[j] * maxH * 0.6 + 2 * DPR;
        ctx.beginPath(); ctx.moveTo(cx + Math.cos(a) * r, cy + Math.sin(a) * r);
        ctx.lineTo(cx + Math.cos(a) * (r + len), cy + Math.sin(a) * (r + len)); ctx.stroke();
      }
    } else if (style === 'wave') {
      ctx.lineWidth = 3 * DPR; ctx.beginPath();
      for (var m = 0; m < n; m++) {
        var px = x0 + m / (n - 1) * width, py = y - vals[m] * maxH;
        if (m === 0) ctx.moveTo(px, py); else ctx.lineTo(px, py);
      }
      ctx.stroke();
    } else {
      var bw = width / n;
      for (var q = 0; q < n; q++) {
        var bh = Math.max(2 * DPR, vals[q] * maxH);
        ctx.fillRect(x0 + q * bw + bw * 0.15, y - bh, bw * 0.7, bh);
        if (l.mirror) { ctx.globalAlpha = num(l.opacity, 1) * 0.35; ctx.fillRect(x0 + q * bw + bw * 0.15, y, bw * 0.7, bh * 0.6); ctx.globalAlpha = num(l.opacity, 1); }
      }
    }
    ctx.restore();
  }

  // ---------------------------------------------------------------- loop
  var dtGlobal = 0;
  function frame(now) {
    requestAnimationFrame(frame);
    var dt = Math.min(0.1, (now - last) / 1000); last = now; dtGlobal = dt;
    var t = (now - t0) / 1000;
    // Smooth mouse & audio bands.
    mouse.sx += (mouse.x - mouse.sx) * Math.min(1, dt * 6);
    mouse.sy += (mouse.y - mouse.sy) * Math.min(1, dt * 6);
    var nb = { bass: avg(0, 8), mid: avg(8, 32), treble: avg(32, 64), all: avg(0, 64) };
    for (var k in nb) bands[k] += (nb[k] - bands[k]) * Math.min(1, dt * 18);

    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.globalAlpha = 1; ctx.globalCompositeOperation = 'source-over'; ctx.filter = 'none';
    ctx.fillStyle = (scene && scene.background) || '#000';
    ctx.fillRect(0, 0, W, H);
    if (!scene) return;
    for (var i = 0; i < scene.layers.length; i++) {
      var l = scene.layers[i], st = layersState[i];
      if (!st || l.visible === false) continue;
      try {
        switch (l.type) {
          case 'image': case 'video': drawMedia(l, st, t); break;
          case 'text': drawText(l, st, t, l.text || ''); break;
          case 'clock':
            var txt = clockText(l);
            if (l.date) { var d = new Date(); txt += '\n' + DAYS[d.getDay()] + ', ' + d.getDate() + ' ' + MONTHS[d.getMonth()]; }
            drawText(l, st, t, txt, 0.32); break;
          case 'particles': drawParticles(l, st, t, dt); break;
          case 'audio_bars': drawBars(l, st, t); break;
        }
      } catch (e) { /* keep rendering other layers */ }
    }
  }
  requestAnimationFrame(frame);

  // Wallpaper Engine-style properties: allow a "scheme color" override of the background.
  window.wallpaperPropertyListener = {
    applyUserProperties: function () {},
    setPaused: function (p) {
      Object.keys(assets).forEach(function (k) { var el = assets[k]; if (el.pause) { if (p) el.pause(); else el.play().catch(function () {}); } });
    }
  };
})();
