// demo-neon：canvas 极光 + 星点 + 时钟 / 日期 / 进程占用。零依赖、可离线、GPU 压力可控。
(() => {
  const canvas = document.getElementById('bg');
  const ctx = canvas.getContext('2d', { alpha: false });
  const clockEl = document.getElementById('clock');
  const dateEl = document.getElementById('date');
  const statsEl = document.getElementById('stats');

  const WEEK = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];
  const pad = (n) => (n < 10 ? '0' + n : String(n));

  let w = 0;
  let h = 0;
  let dpr = 1;
  let stars = [];
  let t = 0;

  function resize() {
    dpr = Math.min(window.devicePixelRatio || 1, 1.5);
    w = window.innerWidth;
    h = window.innerHeight;
    canvas.width = Math.max(1, Math.floor(w * dpr));
    canvas.height = Math.max(1, Math.floor(h * dpr));
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    const count = Math.round((w * h) / 26000);
    stars = Array.from({ length: Math.min(count, 240) }, () => ({
      x: Math.random() * w,
      y: Math.random() * h,
      r: Math.random() * 1.4 + 0.3,
      a: Math.random() * 0.6 + 0.15,
      v: Math.random() * 0.18 + 0.02,
    }));

    // 暗角渐变也只建一次，跟着 resize 走。
    const minDim = Math.min(w, h);
    vignette = ctx.createRadialGradient(
      w * 0.5,
      h * 0.55,
      minDim * 0.25,
      w * 0.5,
      h * 0.55,
      minDim * 0.95
    );
    vignette.addColorStop(0, 'rgba(0,0,0,0)');
    vignette.addColorStop(1, 'rgba(0,0,0,0.62)');
  }

  const blobs = [
    { hue: 196, sat: 88, orbit: 0.36, speed: 0.00022, sx: 0.34, sy: 0.42, r: 0.62 },
    { hue: 264, sat: 82, orbit: 0.42, speed: -0.00017, sx: 0.68, sy: 0.34, r: 0.55 },
    { hue: 158, sat: 74, orbit: 0.5, speed: 0.00013, sx: 0.52, sy: 0.72, r: 0.48 },
    { hue: 320, sat: 78, orbit: 0.3, speed: -0.00024, sx: 0.8, sy: 0.7, r: 0.4 },
  ];

  // 极光球精灵：渐变只建一次，逐帧只缩放 drawImage。
  // 每帧 createRadialGradient 很贵，这一处就能把 CPU 砍掉一半以上。
  const BLOB_TEX = 512;
  const blobSprites = blobs.map((b) => {
    const cv = document.createElement('canvas');
    cv.width = BLOB_TEX;
    cv.height = BLOB_TEX;
    const c = cv.getContext('2d');
    const half = BLOB_TEX / 2;
    const g = c.createRadialGradient(half, half, 0, half, half, half);
    g.addColorStop(0, `hsla(${b.hue}, ${b.sat}%, 62%, 0.34)`);
    g.addColorStop(0.45, `hsla(${b.hue}, ${b.sat}%, 48%, 0.16)`);
    g.addColorStop(1, `hsla(${b.hue}, ${b.sat}%, 40%, 0)`);
    c.fillStyle = g;
    c.fillRect(0, 0, BLOB_TEX, BLOB_TEX);
    return cv;
  });

  let vignette = null;
  let lastPaint = 0;

  function draw(now) {
    // 与 deep-space 一致：壁纸必须一直动，不理会 prefers-reduced-motion
    // （本机系统开了「减少动画」，照做的话极光会冻住）。
    // 30fps 足够：极光/星点都是很慢的运动。
    requestAnimationFrame(draw);
    if (now - lastPaint < 31) return;
    lastPaint = now;
    t = now;
    const minDim = Math.min(w, h);

    ctx.globalCompositeOperation = 'source-over';
    ctx.fillStyle = '#05070d';
    ctx.fillRect(0, 0, w, h);

    // 星点
    for (const s of stars) {
      s.y -= s.v;
      if (s.y < -4) s.y = h + 4;
      const twinkle = 0.65 + 0.35 * Math.sin((t * 0.0012 + s.x) * 1.7);
      ctx.globalAlpha = s.a * twinkle;
      ctx.fillStyle = '#cfe6ff';
      ctx.beginPath();
      ctx.arc(s.x, s.y, s.r, 0, Math.PI * 2);
      ctx.fill();
    }
    ctx.globalAlpha = 1;

    // 极光球
    ctx.globalCompositeOperation = 'lighter';
    for (let i = 0; i < blobs.length; i++) {
      const b = blobs[i];
      const cx = (b.sx + Math.cos(t * b.speed + b.hue) * 0.16) * w;
      const cy = (b.sy + Math.sin(t * b.speed * 1.4 + b.hue) * 0.14) * h;
      const r = minDim * b.orbit * (1 + 0.08 * Math.sin(t * 0.0006 + b.sx * 9));
      ctx.drawImage(blobSprites[i], cx - r, cy - r, r * 2, r * 2);
    }

    // 暗角
    if (vignette) {
      ctx.globalCompositeOperation = 'source-over';
      ctx.fillStyle = vignette;
      ctx.fillRect(0, 0, w, h);
    }
  }

  function tickClock() {
    const d = new Date();
    clockEl.textContent = pad(d.getHours()) + ':' + pad(d.getMinutes());
    dateEl.textContent =
      d.getFullYear() +
      '.' +
      pad(d.getMonth() + 1) +
      '.' +
      pad(d.getDate()) +
      '  ' +
      WEEK[d.getDay()];
  }

  // Rust 主进程每 5s 推一次：{ cpu: 2.4, mem: 428 }
  let statsAt = 0;
  window.__wallStats = function (s) {
    if (!s || !statsEl) return;
    const cpu = Number(s.cpu);
    const mem = Number(s.mem);
    if (!isFinite(cpu) || !isFinite(mem)) return;
    statsEl.textContent =
      'CPU ' + Math.max(0, cpu).toFixed(1) + '%  ·  ' + Math.max(0, Math.round(mem)) + ' MB';
    statsEl.classList.add('live');
    statsAt = performance.now();
  };

  // 20s 没收到推送（例如直接用浏览器预览）就把这行收起来。
  setInterval(() => {
    if (statsAt && performance.now() - statsAt > 20000) statsEl.classList.remove('live');
  }, 5000);

  window.addEventListener('resize', resize);
  resize();
  tickClock();
  setInterval(tickClock, 1000);
  requestAnimationFrame(draw);

  const mode = (m) => {
    if (m === 'pause') document.documentElement.style.visibility = 'hidden';
    if (m === 'resume') document.documentElement.style.visibility = '';
  };
  window.__wallPause = mode;
})();
