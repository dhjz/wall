// deep-space：南极黑夜星空。
//
// 视角：以南天极为圆心做等距方位投影（极地全天空视角），整片天空绕极点
// 缓慢自转，所以画面永远是一整块南极星空，不会有星座转出画面后只剩空屏。
//
// 性能：星云 / 银河 / 星尘一次性烘焙进一张「天空贴图」，逐帧只做
// 「绕极点旋转贴图 + 几十颗亮星闪烁 + 流星」。掉帧时单向降级，不回升。
//
// 注意：不要用 prefers-reduced-motion 关掉动画——壁纸本来就是动态的，
// 而且本机系统一开「减少动画」就会彻底静止，用户会以为程序坏了。
(() => {
  'use strict';

  const canvas = document.getElementById('sky');
  const ctx = canvas.getContext('2d', { alpha: false });
  const clockEl = document.getElementById('clock');
  const dateEl = document.getElementById('date');
  const statsEl = document.getElementById('stats');

  const TAU = Math.PI * 2;
  const DEG = Math.PI / 180;
  // 主画布像素上限：4K + 多屏时也不至于把显存吃满。
  const PX_BUDGET = 5.5e6;
  // 天空贴图相对屏幕的采样倍率（贴图越小越省内存，星点会略软）。
  const TEX_SCALE = 0.62;
  // 绕南天极转一整圈的时间：9 分钟，肉眼能明显看到在转，又不至于晃。
  const SPIN_PERIOD = 540;
  // 0 度赤经朝向屏幕正上方，具体构图靠 RA0 微调。
  const RA0 = -20 * DEG;
  const WEEK = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];

  let w = 0;
  let h = 0;
  let dpr = 1;
  let R = 1; // 投影圆半径（CSS px），覆盖整个视口
  let scale = 1; // px / 弧度（南天极到赤道的距离 = 90°）
  let poleX = 0;
  let poleY = 0;
  let sky = null;
  let skyCss = 0; // 贴图在屏幕上的边长（CSS px）
  let stars = [];
  let meteors = [];
  let nextMeteor = 0;
  let meteorsOn = true;
  let degrade = 0;
  let ema = 16.7;
  let slowFrames = 0;
  let rafId = 0;
  let lastFrame = 0;
  let lastPaint = 0;
  let paused = false;

  const clamp = (v, lo, hi) => (v < lo ? lo : v > hi ? hi : v);
  const pad = (n) => (n < 10 ? '0' + n : String(n));

  // ---------------------------------------------------------------- 天文坐标

  // 赤道坐标单位向量。
  function eqUnit(raDeg, decDeg) {
    const ra = raDeg * DEG;
    const dec = decDeg * DEG;
    return [Math.cos(dec) * Math.cos(ra), Math.cos(dec) * Math.sin(ra), Math.sin(dec)];
  }

  function cross(a, b) {
    return [
      a[1] * b[2] - a[2] * b[1],
      a[2] * b[0] - a[0] * b[2],
      a[0] * b[1] - a[1] * b[0],
    ];
  }

  // 银道坐标系：z 轴指向北银极，x 轴指向银心。
  const NGP = eqUnit(192.85948, 27.12825);
  const GC = eqUnit(266.40499, -28.93617);
  const GB = cross(NGP, GC); // 银经 90° 方向
  // 银心指向南天极一侧，画面中央偏亮的区域要往这边压。
  const GC_NORM = (function () {
    const m = Math.hypot(GC[0], GC[1], GC[2]);
    return [GC[0] / m, GC[1] / m, GC[2] / m];
  })();

  // 屏幕极坐标（角度 θ、半径比 rr）→ 赤道单位向量。
  function dirFromPolar(rr, th) {
    const colat = rr * (Math.PI / 2);
    const ra = th + RA0;
    const s = Math.sin(colat);
    const c = Math.cos(colat);
    return [s * Math.cos(ra), s * Math.sin(ra), -c];
  }

  function galacticSin(v) {
    return v[0] * NGP[0] + v[1] * NGP[1] + v[2] * NGP[2];
  }

  // 赤道坐标 → 屏幕坐标（含自转）。
  function projectSky(raDeg, decDeg, spin) {
    const rr = (90 + decDeg) / 90; // 0（极点）~ 1（赤道），负值＝北天
    const th = raDeg * DEG - RA0 + spin;
    return [poleX + rr * R * Math.sin(th), poleY - rr * R * Math.cos(th)];
  }

  // 银道坐标 (l, b) → 赤道单位向量。
  function dirFromGalactic(lRad, bRad) {
    const cb = Math.cos(bRad);
    const sb = Math.sin(bRad);
    const cl = Math.cos(lRad);
    const sl = Math.sin(lRad);
    return [
      GC[0] * cb * cl + GB[0] * cb * sl + NGP[0] * sb,
      GC[1] * cb * cl + GB[1] * cb * sl + NGP[1] * sb,
      GC[2] * cb * cl + GB[2] * cb * sl + NGP[2] * sb,
    ];
  }

  // ---------------------------------------------------------------- 噪声

  // 整数哈希 → [0,1)。确定性，保证每次烘焙出的银河一样。
  function hash2(ix, iy) {
    let h = Math.imul(ix, 0x27d4eb2d) ^ Math.imul(iy, 0x165667b1);
    h = Math.imul(h ^ (h >>> 15), 0x85ebca6b);
    h ^= h >>> 13;
    h = Math.imul(h, 0xc2b2ae35);
    h ^= h >>> 16;
    return (h >>> 0) / 4294967296;
  }

  // 值噪声（三维）。天空是球面，噪声必须在球面上连续，否则极点会出现放射纹、
  // 赤经 0h 处会出现接缝——而贴图整体旋转时这些瑕疵会非常显眼。
  function hash3(ix, iy, iz) {
    let h =
      Math.imul(ix, 0x27d4eb2d) ^ Math.imul(iy, 0x165667b1) ^ Math.imul(iz, 0x9e3779b1);
    h = Math.imul(h ^ (h >>> 15), 0x85ebca6b);
    h ^= h >>> 13;
    h = Math.imul(h, 0xc2b2ae35);
    h ^= h >>> 16;
    return (h >>> 0) / 4294967296;
  }

  function noise3(x, y, z) {
    const ix = Math.floor(x);
    const iy = Math.floor(y);
    const iz = Math.floor(z);
    const fx = x - ix;
    const fy = y - iy;
    const fz = z - iz;
    const ux = fx * fx * (3 - 2 * fx);
    const uy = fy * fy * (3 - 2 * fy);
    const uz = fz * fz * (3 - 2 * fz);
    const c000 = hash3(ix, iy, iz);
    const c100 = hash3(ix + 1, iy, iz);
    const c010 = hash3(ix, iy + 1, iz);
    const c110 = hash3(ix + 1, iy + 1, iz);
    const c001 = hash3(ix, iy, iz + 1);
    const c101 = hash3(ix + 1, iy, iz + 1);
    const c011 = hash3(ix, iy + 1, iz + 1);
    const c111 = hash3(ix + 1, iy + 1, iz + 1);
    const x00 = c000 * (1 - ux) + c100 * ux;
    const x10 = c010 * (1 - ux) + c110 * ux;
    const x01 = c001 * (1 - ux) + c101 * ux;
    const x11 = c011 * (1 - ux) + c111 * ux;
    const y0 = x00 * (1 - uy) + x10 * uy;
    const y1 = x01 * (1 - uy) + x11 * uy;
    return y0 * (1 - uz) + y1 * uz;
  }

  // ---------------------------------------------------------------- 星点精灵

  function starSprite(inner, outer) {
    const size = 64;
    const cv = document.createElement('canvas');
    cv.width = size;
    cv.height = size;
    const c = cv.getContext('2d');
    const half = size / 2;
    const g = c.createRadialGradient(half, half, 0, half, half, half);
    g.addColorStop(0, 'rgba(255,255,255,1)');
    g.addColorStop(0.16, `rgba(${inner},0.9)`);
    g.addColorStop(0.4, `rgba(${outer},0.2)`);
    g.addColorStop(1, `rgba(${outer},0)`);
    c.fillStyle = g;
    c.fillRect(0, 0, size, size);
    return cv;
  }

  const SPRITES = [
    starSprite('238,246,255', '150,190,255'),
    starSprite('214,228,255', '120,160,255'),
    starSprite('255,238,212', '255,186,120'),
  ];

  function heroSprite() {
    const size = 128;
    const half = size / 2;
    const cv = document.createElement('canvas');
    cv.width = size;
    cv.height = size;
    const c = cv.getContext('2d');

    const glow = c.createRadialGradient(half, half, 0, half, half, half * 0.7);
    glow.addColorStop(0, 'rgba(255,255,255,1)');
    glow.addColorStop(0.14, 'rgba(230,240,255,0.7)');
    glow.addColorStop(0.36, 'rgba(160,192,255,0.15)');
    glow.addColorStop(1, 'rgba(120,160,255,0)');
    c.fillStyle = glow;
    c.fillRect(0, 0, size, size);

    c.globalCompositeOperation = 'lighter';
    const horizontal = c.createLinearGradient(0, half, size, half);
    horizontal.addColorStop(0, 'rgba(200,225,255,0)');
    horizontal.addColorStop(0.5, 'rgba(255,255,255,0.8)');
    horizontal.addColorStop(1, 'rgba(200,225,255,0)');
    c.fillStyle = horizontal;
    c.fillRect(0, half - 0.8, size, 1.6);

    const vertical = c.createLinearGradient(half, 0, half, size);
    vertical.addColorStop(0, 'rgba(200,225,255,0)');
    vertical.addColorStop(0.5, 'rgba(255,255,255,0.5)');
    vertical.addColorStop(1, 'rgba(200,225,255,0)');
    c.fillStyle = vertical;
    c.fillRect(half - 0.7, 0, 1.4, size);

    return cv;
  }

  const HERO = heroSprite();

  // ---------------------------------------------------------------- 亮星星表
  //
  // 只放肉眼最亮的那批南天恒星（mag 约 < 3.5），它们负责「南十字」「指极星」
  // 这些能认出来的形状；更暗的星尘全部烘焙进贴图，逐帧不画。

  const CATALOG = [
    // 南十字
    { ra: 186.65, dec: -63.099, mag: 0.77, sprite: 1 },
    { ra: 191.93, dec: -59.689, mag: 1.25, sprite: 1 },
    { ra: 187.79, dec: -57.113, mag: 1.59, sprite: 2 },
    { ra: 183.79, dec: -58.749, mag: 2.79, sprite: 1 },
    { ra: 185.34, dec: -60.401, mag: 3.59, sprite: 1 },
    // 指极星（半人马座 α / β）
    { ra: 219.90, dec: -60.835, mag: -0.27, sprite: 2, hero: true },
    { ra: 210.96, dec: -60.373, mag: 0.61, sprite: 1 },
    // 老人星、水委一
    { ra: 95.99, dec: -52.696, mag: -0.72, sprite: 1, hero: true },
    { ra: 24.43, dec: -57.237, mag: 0.46, sprite: 1 },
    // 船底 / 船帆 / 孔雀
    { ra: 138.30, dec: -69.717, mag: 1.67, sprite: 1 },
    { ra: 122.38, dec: -47.337, mag: 1.75, sprite: 1 },
    { ra: 131.18, dec: -54.709, mag: 1.96, sprite: 1 },
    { ra: 140.53, dec: -55.011, mag: 2.5, sprite: 0 },
    { ra: 160.72, dec: -64.394, mag: 2.74, sprite: 0 },
    { ra: 306.42, dec: -56.735, mag: 1.94, sprite: 1 },
    // 天炉 / 杜鹃 / 水蛇
    { ra: 22.09, dec: -60.260, mag: 2.87, sprite: 1 },
    { ra: 29.69, dec: -61.569, mag: 2.86, sprite: 0 },
    { ra: 6.44, dec: -77.254, mag: 2.80, sprite: 0 },
    // 豺狼 / 半人马
    { ra: 220.48, dec: -47.388, mag: 2.3, sprite: 0 },
    { ra: 224.63, dec: -43.134, mag: 2.68, sprite: 0 },
    { ra: 208.88, dec: -47.288, mag: 2.55, sprite: 0 },
    { ra: 190.38, dec: -48.960, mag: 2.20, sprite: 0 },
    // 圆规 / 苍蝇 / 南冕
    { ra: 220.62, dec: -64.975, mag: 3.19, sprite: 0 },
    { ra: 189.29, dec: -69.136, mag: 2.69, sprite: 0 },
    { ra: 287.44, dec: -37.904, mag: 2.29, sprite: 0 },
    // 天鹤 / 凤凰 / 网罟
    { ra: 331.45, dec: -41.868, mag: 3.31, sprite: 0 },
    { ra: 35.49, dec: -42.616, mag: 2.40, sprite: 0 },
    { ra: 260.83, dec: -64.394, mag: 3.11, sprite: 0 },
    // 波江座
    { ra: 44.57, dec: -40.305, mag: 2.88, sprite: 0 },
    { ra: 45.57, dec: -50.980, mag: 3.30, sprite: 0 },
    // 南鱼 / 天燕
    { ra: 344.37, dec: -29.622, mag: 1.16, sprite: 1 },
    { ra: 16.19, dec: -65.482, mag: 3.31, sprite: 0 },
    // 杜鹃座 47（球状星团，当亮星画）
    { ra: 6.03, dec: -72.081, mag: 4.0, sprite: 1 },
  ];

  // ---------------------------------------------------------------- 天空烘焙

  function bakeSky() {
    const size = Math.max(8, Math.round(2 * R * TEX_SCALE));
    const cv = document.createElement('canvas');
    cv.width = size;
    cv.height = size;
    const g = cv.getContext('2d');
    const cx = size / 2;
    const cy = size / 2;
    const rp = size / 2;

    // 1) 银河弥散：半分辨率逐像素算银纬，再平滑放大（省 CPU，光本来就软）。
    const G = Math.max(64, Math.round(size / 2));
    const gc = document.createElement('canvas');
    gc.width = G;
    gc.height = G;
    const gctx = gc.getContext('2d');
    const img = gctx.createImageData(G, G);
    const data = img.data;

    for (let py = 0; py < G; py++) {
      const ny = ((py + 0.5) / G) * 2 - 1;
      for (let px = 0; px < G; px++) {
        const nx = ((px + 0.5) / G) * 2 - 1;
        const o = (py * G + px) * 4;
        const rr2 = nx * nx + ny * ny;
        if (rr2 > 1.0) {
          data[o + 3] = 0;
          continue;
        }
        const rr = Math.sqrt(rr2);
        const th = Math.atan2(nx, -ny);
        const v = dirFromPolar(rr, th);
        // 银纬正弦：0 就是银道面。
        const sb = galacticSin(v);
        const center = clamp(v[0] * GC_NORM[0] + v[1] * GC_NORM[1] + v[2] * GC_NORM[2], 0, 1);

        // 三层宽度：亮脊 + 主带 + 外围薄雾。这里刻意铺得宽一些：
        // 南天极视角下银河本来就绕着画面边缘走，太窄就只剩一根细线。
        const bb = sb * sb;
        const core = Math.exp(-bb / (0.028 * 0.028));
        const mid = Math.exp(-bb / (0.085 * 0.085));
        const halo = Math.exp(-bb / (0.22 * 0.22));

        // 球面噪声：星云团块（低频）+ 撕裂细节（高频）。
        const n1 = noise3(v[0] * 4.4, v[1] * 4.4, v[2] * 4.4);
        const n2 = noise3(v[0] * 13.5, v[1] * 13.5, v[2] * 13.5);
        const cloud = 0.3 + 1.5 * (n1 * n1 * 0.55 + n1 * 0.45) * (0.3 + 0.85 * n2);

        // 暗尘：贴着银道面、由更细的噪声决定哪里被挡住（星云越亮，暗缝越明显）。
        const dn = noise3(v[0] * 21, v[1] * 21, v[2] * 21);
        const fine = noise3(v[0] * 46, v[1] * 46, v[2] * 46);
        const dustBand = Math.exp(-bb / (0.06 * 0.06));
        const dust = dustBand * (0.55 * Math.pow(dn, 2.2) + 0.5 * Math.pow(fine, 3));

        let dens = (0.3 * halo + 0.5 * mid + 0.62 * core) * cloud;
        dens *= 0.4 + 0.8 * Math.pow(center, 0.9); // 越靠近银心越亮
        dens *= 1 - 0.9 * dust;
        // 极点附近淡一点，贴图圆心不至于糊成一团。
        dens *= 0.55 + 0.45 * Math.min(1, rr * 1.5);

        const a = clamp(dens * 0.8, 0, 0.74);
        if (a <= 0.004) {
          data[o + 3] = 0;
          continue;
        }
        const warm = Math.pow(center, 2.2);
        data[o] = Math.round(110 + 106 * warm);
        data[o + 1] = Math.round(132 + 68 * warm);
        data[o + 2] = Math.round(198 - 18 * warm);
        data[o + 3] = Math.round(clamp(a, 0, 1) * 255);
      }
    }
    gctx.putImageData(img, 0, 0);

    g.globalCompositeOperation = 'lighter';
    g.imageSmoothingQuality = 'high';
    g.drawImage(gc, 0, 0, size, size);

    // 2) 大尺度星云补丁：大小麦哲伦、船底座星云、煤袋。
    //    用一串低 alpha 的软斑叠出来，避免变成一颗「白鸡蛋」。
    const softPatch = (raDeg, decDeg, rxDeg, ryDeg, rot, rgb, alpha, erase) => {
      const rr = (90 + decDeg) / 90;
      const th = raDeg * DEG - RA0;
      const x = cx + rr * rp * Math.sin(th);
      const y = cy - rr * rp * Math.cos(th);
      const rx = Math.max(1, rxDeg * DEG * scale * TEX_SCALE);
      const ry = Math.max(1, ryDeg * DEG * scale * TEX_SCALE);
      g.save();
      g.translate(x, y);
      g.rotate(rot);
      g.scale(1, ry / rx);
      const grd = g.createRadialGradient(0, 0, 0, 0, 0, rx);
      if (erase) {
        grd.addColorStop(0, `rgba(0,0,0,${alpha})`);
        grd.addColorStop(0.5, `rgba(0,0,0,${alpha * 0.5})`);
        grd.addColorStop(1, 'rgba(0,0,0,0)');
      } else {
        grd.addColorStop(0, `rgba(${rgb},${alpha})`);
        grd.addColorStop(0.45, `rgba(${rgb},${alpha * 0.46})`);
        grd.addColorStop(1, `rgba(${rgb},0)`);
      }
      g.fillStyle = grd;
      g.beginPath();
      g.arc(0, 0, rx, 0, TAU);
      g.fill();
      g.restore();
    };

    // 大麦哲伦云：一条倾斜的棒 + 周围松散的气体。
    softPatch(80.9, -69.75, 5.2, 3.2, -0.55, '176,196,232', 0.26);
    softPatch(79.6, -69.2, 2.6, 1.7, -0.4, '198,210,238', 0.18);
    softPatch(82.6, -70.3, 2.2, 1.3, -0.7, '170,190,228', 0.14);
    softPatch(80.9, -69.75, 1.9, 0.55, -0.55, '226,214,196', 0.2);
    // 小麦哲伦云
    softPatch(13.2, -72.83, 2.8, 2.0, 0.4, '180,198,236', 0.22);
    softPatch(12.4, -73.3, 1.3, 0.9, 0.2, '196,210,238', 0.15);
    // 船底座大星云（偏暖粉）
    softPatch(161.27, -59.867, 1.6, 1.0, 0.25, '255,198,178', 0.13);
    // 煤袋星云：紧挨着南十字，把银河擦掉一块。
    g.globalCompositeOperation = 'destination-out';
    softPatch(192.5, -62.5, 2.4, 1.9, 0.1, '', 0.55, true);
    softPatch(187.3, -63.6, 1.2, 0.9, 0.1, '', 0.4, true);

    // 4) 星尘：60% 均匀铺满，40% 贴着银河（银河的颗粒感靠它）。
    g.globalCompositeOperation = 'lighter';
    const dotRgb = (k) =>
      k < 0.18 ? '255,234,206' : k < 0.5 ? '226,238,255' : '204,220,255';
    // 小光斑精灵，画亮一点的星时用
    const glow = document.createElement('canvas');
    glow.width = 16;
    glow.height = 16;
    const gl = glow.getContext('2d');
    const gg = gl.createRadialGradient(8, 8, 0, 8, 8, 8);
    gg.addColorStop(0, 'rgba(255,255,255,1)');
    gg.addColorStop(0.35, 'rgba(220,235,255,0.35)');
    gg.addColorStop(1, 'rgba(180,210,255,0)');
    gl.fillStyle = gg;
    gl.fillRect(0, 0, 16, 16);

    const area = (size / (2560 * 0.62)) ** 2;
    const fieldCount = Math.round(2600 * Math.max(0.7, area));
    const bandCount = Math.round(1700 * Math.max(0.7, area));

    for (let i = 0; i < fieldCount; i++) {
      // 面元均匀：半径按 sqrt 采样
      const rad = Math.sqrt(hash2(i, 31)) * rp * 0.995;
      const ang = hash2(i, 37) * TAU;
      const x = cx + rad * Math.cos(ang);
      const y = cy + rad * Math.sin(ang);
      const k = hash2(i, 41);
      const s = 0.6 + hash2(i, 43) * 1.5;
      g.globalAlpha = 0.05 + Math.pow(k, 2.6) * 0.72;
      g.fillStyle = `rgb(${dotRgb(k)})`;
      if (k > 0.94) {
        const gs = s * 5;
        g.drawImage(glow, x - gs / 2, y - gs / 2, gs, gs);
      } else {
        g.fillRect(x, y, s, s);
      }
    }

    for (let i = 0; i < bandCount; i++) {
      // 贴着银道面撒，用一个高斯近似（连续三次采样取均值）
      const l = hash2(i, 47) * TAU;
      const off = (hash2(i, 53) + hash2(i, 59) + hash2(i, 61) - 1.5) * 0.12;
      const v = dirFromGalactic(l, off);
      const rr = 1 + Math.asin(clamp(v[2], -1, 1)) / (Math.PI / 2);
      const th = Math.atan2(v[1], v[0]) - RA0;
      const rad = rr * rp;
      const x = cx + rad * Math.sin(th);
      const y = cy - rad * Math.cos(th);
      if (Math.hypot(x - cx, y - cy) > rp * 0.995) continue;
      const k = hash2(i, 67);
      const s = 0.55 + hash2(i, 71) * 1.4;
      g.globalAlpha = 0.06 + Math.pow(k, 2) * 0.62;
      g.fillStyle = `rgb(${dotRgb(k)})`;
      if (k > 0.96) {
        const gs = s * 5;
        g.drawImage(glow, x - gs / 2, y - gs / 2, gs, gs);
      } else {
        g.fillRect(x, y, s, s);
      }
    }
    g.globalAlpha = 1;
    g.globalCompositeOperation = 'source-over';

    // 5) 圆形边缘淡出：贴图要随自转旋转，边缘必须是旋转不变的圆。
    g.globalCompositeOperation = 'destination-in';
    const mask = g.createRadialGradient(cx, cy, rp * 0.93, cx, cy, rp);
    mask.addColorStop(0, 'rgba(0,0,0,1)');
    mask.addColorStop(0.6, 'rgba(0,0,0,0.85)');
    mask.addColorStop(1, 'rgba(0,0,0,0)');
    g.fillStyle = mask;
    g.beginPath();
    g.arc(cx, cy, rp, 0, TAU);
    g.fill();
    g.globalCompositeOperation = 'source-over';

    sky = cv;
    skyCss = size / TEX_SCALE;
  }

  // ---------------------------------------------------------------- 尺寸

  function buildStars() {
    stars = [];
    for (const s of CATALOG) {
      const mag = s.mag;
      const size = s.hero ? 46 : clamp(32 - mag * 4.2, 13, 30);
      stars.push({
        ra: s.ra,
        dec: s.dec,
        img: s.hero ? HERO : SPRITES[s.sprite],
        size,
        alpha: s.hero ? 0.95 : clamp(0.86 - mag * 0.12, 0.34, 0.86),
        phase: Math.random() * TAU,
        speed: 0.5 + Math.random() * 1.6,
      });
    }
  }

  function resize() {
    w = Math.max(64, window.innerWidth);
    h = Math.max(64, window.innerHeight);

    dpr = clamp(window.devicePixelRatio || 1, 0.75, 1.5);
    if (degrade >= 2) dpr = Math.min(dpr, 1);
    if (w * h * dpr * dpr > PX_BUDGET) dpr = Math.sqrt(PX_BUDGET / (w * h));
    dpr = clamp(dpr, 0.7, 1.5);

    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.imageSmoothingQuality = 'low';

    // 南天极放在画面正中：星空绕极点自转时，整片天空原地转，构图永远不会跑掉。
    poleX = w / 2;
    poleY = h / 2;
    // 半对角线，保证旋转后的圆盘始终盖住整个视口（多留 3%）。
    R = Math.hypot(w / 2, h / 2) * 1.03;
    scale = R / (Math.PI / 2);

    bakeSky();
    buildStars();
    paint(lastFrame ? lastFrame / 1000 : 0, false);
  }

  // ---------------------------------------------------------------- 逐帧绘制

  function drawStars(t) {
    const spin = t * (TAU / SPIN_PERIOD);
    for (const st of stars) {
      const p = projectSky(st.ra, st.dec, spin);
      if (p[0] < -40 || p[1] < -40 || p[0] > w + 40 || p[1] > h + 40) continue;
      // 闪烁：两个不可通约的频率叠加，看起来不机械
      const tw =
        0.72 +
        0.19 * Math.sin(t * st.speed + st.phase) +
        0.09 * Math.sin(t * st.speed * 2.17 + st.phase * 1.7);
      const size = st.size;
      const half = size / 2;
      ctx.globalAlpha = clamp(st.alpha * tw, 0, 1);
      ctx.drawImage(st.img, p[0] - half, p[1] - half, size, size);
    }
    ctx.globalAlpha = 1;
  }

  function spawnMeteor(t) {
    const dir = Math.random() < 0.5 ? 1 : -1;
    const angle = 0.34 + Math.random() * 0.3;
    const speed = 560 + Math.random() * 520;
    meteors.push({
      x: dir > 0 ? Math.random() * w * 0.45 : w * (0.55 + Math.random() * 0.45),
      y: h * (0.01 + Math.random() * 0.32),
      vx: dir * Math.cos(angle) * speed,
      vy: Math.sin(angle) * speed,
      born: t,
      life: 0.7 + Math.random() * 0.5,
      len: 90 + Math.random() * 190,
    });
  }

  function drawMeteors(t) {
    for (let i = meteors.length - 1; i >= 0; i--) {
      const m = meteors[i];
      const age = t - m.born;
      if (age > m.life) {
        meteors.splice(i, 1);
        continue;
      }
      const p = age / m.life;
      const fade = Math.sin(Math.PI * clamp(p, 0, 1));
      const hx = m.x + m.vx * age;
      const hy = m.y + m.vy * age;
      const speed = Math.hypot(m.vx, m.vy) || 1;
      const len = m.len * (0.4 + 0.6 * Math.min(1, p * 2));
      const tx = hx - (m.vx / speed) * len;
      const ty = hy - (m.vy / speed) * len;

      const grd = ctx.createLinearGradient(hx, hy, tx, ty);
      grd.addColorStop(0, `rgba(242,248,255,${(0.9 * fade).toFixed(3)})`);
      grd.addColorStop(0.35, `rgba(190,216,255,${(0.34 * fade).toFixed(3)})`);
      grd.addColorStop(1, 'rgba(140,175,255,0)');

      ctx.globalAlpha = 1;
      ctx.strokeStyle = grd;
      ctx.lineWidth = 2;
      ctx.lineCap = 'round';
      ctx.beginPath();
      ctx.moveTo(hx, hy);
      ctx.lineTo(tx, ty);
      ctx.stroke();

      const hs = 28;
      ctx.globalAlpha = clamp(fade, 0, 1);
      ctx.drawImage(SPRITES[0], hx - hs / 2, hy - hs / 2, hs, hs);
    }
    ctx.globalAlpha = 1;
  }

  function paint(t, animate) {
    const spin = animate ? t * (TAU / SPIN_PERIOD) : 0;

    ctx.globalCompositeOperation = 'source-over';
    ctx.globalAlpha = 1;
    ctx.fillStyle = '#04060e';
    ctx.fillRect(0, 0, w, h);

    if (sky) {
      ctx.save();
      ctx.translate(poleX, poleY);
      ctx.rotate(spin);
      ctx.globalCompositeOperation = 'lighter';
      ctx.drawImage(sky, -skyCss / 2, -skyCss / 2, skyCss, skyCss);
      ctx.restore();
    }

    ctx.globalCompositeOperation = 'lighter';
    drawStars(animate ? t : 0);
    if (animate && meteorsOn) drawMeteors(t);

    ctx.globalAlpha = 1;
    ctx.globalCompositeOperation = 'source-over';
  }

  // ---------------------------------------------------------------- 自适应降级

  function adapt() {
    if (ema > 21) slowFrames += 1;
    else slowFrames = Math.max(0, slowFrames - 2);

    if (degrade === 0 && slowFrames > 120) {
      // 约 2 秒持续掉帧：先牺牲流星，画面主体不变。
      degrade = 1;
      meteorsOn = false;
    } else if (degrade === 1 && slowFrames > 300) {
      // 还是慢，把渲染分辨率压到 1.0。
      degrade = 2;
      resize();
    }
  }

  function frame(now) {
    rafId = 0;
    window.__frames = (window.__frames | 0) + 1;
    if (paused) return;

    const t = now / 1000;
    if (lastFrame) {
      const dt = now - lastFrame;
      if (dt > 0 && dt < 500) ema = ema * 0.93 + dt * 0.07;
      adapt();
    }
    lastFrame = now;

    // 星空转得很慢，30fps 足够顺滑，还能把 CPU 砍掉近一半。
    if (now - lastPaint >= 31) {
      lastPaint = now;
      if (meteorsOn && t > nextMeteor) {
        spawnMeteor(t);
        nextMeteor = t + 9 + Math.random() * 13;
      }
      paint(t, true);
    }

    rafId = requestAnimationFrame(frame);
  }

  // ---------------------------------------------------------------- 生命周期

  function start() {
    if (!rafId) rafId = requestAnimationFrame(frame);
  }

  let resizeTimer = 0;
  window.addEventListener('resize', () => {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(resize, 220);
  });

  document.addEventListener('visibilitychange', () => {
    paused = document.hidden;
    if (paused) {
      if (rafId) cancelAnimationFrame(rafId);
      rafId = 0;
    } else {
      lastFrame = 0;
      ema = 16.7;
      slowFrames = 0;
      start();
    }
  });

  // ---------------------------------------------------------------- HUD

  function tickClock() {
    const d = new Date();
    if (clockEl) clockEl.textContent = pad(d.getHours()) + ':' + pad(d.getMinutes());
    if (dateEl) {
      dateEl.textContent =
        d.getFullYear() +
        '.' +
        pad(d.getMonth() + 1) +
        '.' +
        pad(d.getDate()) +
        '  ' +
        WEEK[d.getDay()];
    }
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

  tickClock();
  setInterval(tickClock, 5000);

  resize();
  start();
})();
