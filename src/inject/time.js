// 通用壁纸 HUD：时钟 + 日期 + 本程序 CPU/内存 + 系统整体 CPU/内存百分比。
//
// 由 src/wallpaper.rs 通过 with_initialization_script 注入每个壁纸页面，
// 所以壁纸包不需要自带 DOM/CSS，也不用把同一段 HUD 复制来复制去。
//
//   showTime()                                         // 默认右下角、深色主题
//   showTime({ position: 'top-left', theme: 'light' }) // 换位置、换浅色主题
//   showTime({ stats: false })                         // 只留时间日期
//   showTime({ enabled: false })                       // 关掉（等同 hideTime()）
//
// 页面加载完成后默认自动显示；不想用就在自己的脚本里写：
//   window.__WALL_HUD = false;
//
// 占用数据来自外壳每 5s 推一次的 window.__wallStats({ cpu, mem, sysCpu, sysMem })。
// 这里会把它包一层：页面自己定义的 __wallStats 仍会先收到数据。
//
// 注意：本文件是 Rust 初始化脚本注入的，直接双击 index.html 在浏览器里
// 预览时没有 showTime；要在浏览器里看 HUD，可手动用 <script> 引入本文件。
(() => {
  'use strict';

  if (window.showTime) return; // 防止重复注入

  const DEFAULT_POSITION = 'bottom-right';
  const DEFAULT_THEME = 'dark';
  const POSITIONS = ['bottom-right', 'bottom-left', 'top-right', 'top-left'];
  const WEEK = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];
  const MAX_Z = 2147483647;
  const STATS_TIMEOUT = 20000;
  const EDGE_X = 'clamp(20px, 2.4vw, 54px)';
  const EDGE_Y = 'clamp(18px, 2.2vw, 44px)';

  const opts = {
    position: DEFAULT_POSITION,
    theme: DEFAULT_THEME,
    stats: true,
    margin: null,
    enabled: true,
  };

  let host = null;
  let hudEl = null;
  let clockEl = null;
  let dateEl = null;
  let statsEl = null;
  let statsSelfEl = null;
  let statsSysEl = null;
  let clockTimer = 0;
  let statsTimer = 0;
  let statsAt = 0;
  let statsHook = null; // 当前装在 window.__wallStats 上的包装
  let pageStats = null; // 包装之前的页面回调
  let userDisabled = false;

  const pad = (n) => (n < 10 ? '0' + n : String(n));

  function normalizePosition(value) {
    const v = String(value || '').toLowerCase().replace(/_/g, '-');
    return POSITIONS.indexOf(v) >= 0 ? v : DEFAULT_POSITION;
  }

  // dark / black = 深色壁纸上的白字；light / white = 浅色壁纸上的黑字。
  function normalizeTheme(value) {
    const v = String(value || '').toLowerCase();
    return v === 'light' || v === 'white' ? 'light' : DEFAULT_THEME;
  }

  function normalizeMargin(value) {
    if (value === null || value === undefined || value === '') return null;
    return typeof value === 'number' ? Math.max(0, value) + 'px' : String(value);
  }

  function build() {
    if (!host) {
      host = document.createElement('div');
      host.id = 'wall-hud';
      host.style.position = 'fixed';
      host.style.zIndex = String(MAX_Z);
      host.style.display = 'block';
      host.style.pointerEvents = 'none';

      const root = host.attachShadow({ mode: 'open' });
      root.innerHTML = `
        <style>
          .hud {
            font-family: "Segoe UI Variable Display", "Segoe UI", system-ui, -apple-system,
              "Microsoft YaHei", sans-serif;
            font-variant-numeric: tabular-nums;
            font-feature-settings: "tnum" 1;
            text-align: right;
            pointer-events: none;
            user-select: none;
            -webkit-user-select: none;
            -webkit-font-smoothing: antialiased;
          }
          .clock {
            font-size: clamp(24px, 2.7vw, 46px);
            font-weight: 200;
            line-height: 1.04;
            letter-spacing: 0.05em;
          }
          .date {
            margin-top: 0.55em;
            font-size: clamp(10px, 0.82vw, 13px);
            letter-spacing: 0.24em;
          }
          .stats {
            margin-top: 0.95em;
            padding-top: 0.7em;
            font-size: clamp(10px, 0.78vw, 12px);
            letter-spacing: 0.1em;
            opacity: 0;
            transition: opacity 0.6s ease;
          }
          .stats.live { opacity: 1; }
          .stats-row + .stats-row { margin-top: 0.28em; }
          :host([data-theme="dark"]) .clock {
            color: rgba(233, 241, 255, 0.9);
            text-shadow: 0 2px 28px rgba(0, 0, 0, 0.85), 0 0 3px rgba(0, 0, 0, 0.55);
          }
          :host([data-theme="dark"]) .date {
            color: rgba(196, 214, 244, 0.55);
            text-shadow: 0 1px 14px rgba(0, 0, 0, 0.9);
          }
          :host([data-theme="dark"]) .stats {
            color: rgba(180, 203, 235, 0.5);
            border-top: 1px solid rgba(255, 255, 255, 0.09);
            text-shadow: 0 1px 12px rgba(0, 0, 0, 0.9);
          }
          :host([data-theme="light"]) .clock {
            color: rgba(16, 22, 32, 0.88);
            text-shadow: 0 1px 18px rgba(255, 255, 255, 0.7), 0 0 3px rgba(255, 255, 255, 0.55);
          }
          :host([data-theme="light"]) .date {
            color: rgba(30, 40, 55, 0.6);
            text-shadow: 0 1px 14px rgba(255, 255, 255, 0.8);
          }
          :host([data-theme="light"]) .stats {
            color: rgba(40, 55, 75, 0.55);
            border-top: 1px solid rgba(0, 0, 0, 0.14);
            text-shadow: 0 1px 12px rgba(255, 255, 255, 0.8);
          }
        </style>
        <div class="hud">
          <div class="clock">--:--</div>
          <div class="date">----.--.--</div>
          <div class="stats">
            <div class="stats-row stats-self">CPU -- · -- MB</div>
            <div class="stats-row stats-sys">系统 CPU -- · 内存 --</div>
          </div>
        </div>
      `;

      hudEl = root.querySelector('.hud');
      clockEl = root.querySelector('.clock');
      dateEl = root.querySelector('.date');
      statsEl = root.querySelector('.stats');
      statsSelfEl = root.querySelector('.stats-self');
      statsSysEl = root.querySelector('.stats-sys');
    }
    if (!host.isConnected) {
      (document.body || document.documentElement).appendChild(host);
    }
  }

  function applyLayout() {
    const m = opts.margin;
    const x = m || EDGE_X;
    const y = m || EDGE_Y;
    const left = opts.position.indexOf('left') >= 0;
    const top = opts.position.indexOf('top') >= 0;

    host.style.left = left ? x : '';
    host.style.right = left ? '' : x;
    host.style.top = top ? y : '';
    host.style.bottom = top ? '' : y;
    hudEl.style.textAlign = left ? 'left' : 'right';
  }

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

  function scheduleClock() {
    const ms = 60000 - (Date.now() % 60000) + 20;
    clockTimer = setTimeout(() => {
      clockTimer = 0;
      tickClock();
      scheduleClock();
    }, ms);
  }

  function startClock() {
    tickClock();
    if (!clockTimer) scheduleClock();
  }

  // 空闲时只有零点几，整数会一直显示 0%——低于 10% 保留一位小数。
  function fmtPercent(n) {
    const v = Math.max(0, Math.min(100, n));
    return (v < 10 ? v.toFixed(1) : v.toFixed(0)) + '%';
  }

  function applyStats(sample) {
    if (!sample || !statsEl || !opts.stats) return;
    const cpu = Number(sample.cpu);
    const mem = Number(sample.mem);
    if (!isFinite(cpu) || !isFinite(mem)) return;
    if (statsSelfEl) {
      statsSelfEl.textContent =
        'CPU ' + Math.max(0, cpu).toFixed(1) + '% · ' + Math.max(0, Math.round(mem)) + ' MB';
    }
    const sysCpu = Number(sample.sysCpu);
    const sysMem = Number(sample.sysMem);
    if (statsSysEl) {
      // 旧版外壳不带这两个字段时整行收起来，不显示占位符。
      if (isFinite(sysCpu) && isFinite(sysMem)) {
        statsSysEl.textContent =
          '系统 CPU ' + fmtPercent(sysCpu) + ' · 内存 ' + fmtPercent(sysMem);
        statsSysEl.style.display = '';
      } else {
        statsSysEl.style.display = 'none';
      }
    }
    statsEl.classList.add('live');
    statsAt = performance.now();
  }

  function uninstallStats() {
    if (!statsHook) return;
    if (window.__wallStats === statsHook) {
      if (pageStats) {
        window.__wallStats = pageStats;
      } else {
        try {
          delete window.__wallStats;
        } catch (e) {
          window.__wallStats = undefined;
        }
      }
    }
    statsHook = null;
    pageStats = null;
  }

  // 页面可能比外壳先定义 __wallStats，也可能在运行中再换一个；每次显示
  // HUD 都重新确认一次，页面回调永远先收到数据，HUD 只做追加显示。
  function syncStats() {
    if (!opts.stats) {
      uninstallStats();
      return;
    }
    if (statsHook && window.__wallStats !== statsHook) {
      statsHook = null;
      pageStats = null;
    }
    if (statsHook) return;

    pageStats = typeof window.__wallStats === 'function' ? window.__wallStats : null;
    const prev = pageStats;
    statsHook = function (sample) {
      if (prev) {
        try {
          prev(sample);
        } catch (e) {
          console.error('[wall-hud] 页面 __wallStats 回调出错:', e);
        }
      }
      applyStats(sample);
    };
    window.__wallStats = statsHook;
  }

  function startWatchdog() {
    if (statsTimer) return;
    statsTimer = setInterval(() => {
      // 页面若在我们的包装之后又改写了 __wallStats，这里补包回去。
      if (statsHook && window.__wallStats !== statsHook) syncStats();
      if (!statsAt || performance.now() - statsAt <= STATS_TIMEOUT) return;
      statsAt = 0;
      if (statsEl) statsEl.classList.remove('live');
    }, 5000);
  }

  function stopWatchdog() {
    if (!statsTimer) return;
    clearInterval(statsTimer);
    statsTimer = 0;
  }

  function showTime(next) {
    const o = next && typeof next === 'object' ? next : {};

    if (o.position !== undefined) opts.position = normalizePosition(o.position);
    if (o.theme !== undefined) opts.theme = normalizeTheme(o.theme);
    if (o.stats !== undefined) opts.stats = !!o.stats;
    if (o.margin !== undefined) opts.margin = normalizeMargin(o.margin);

    if (o.enabled === false) {
      hideTime();
      return;
    }
    if (o.enabled === true) userDisabled = false;
    if (userDisabled) return;

    opts.enabled = true;
    build();
    applyLayout();
    host.setAttribute('data-theme', opts.theme);

    startClock();

    if (opts.stats) {
      statsEl.style.display = '';
      syncStats();
      startWatchdog();
    } else {
      statsEl.style.display = 'none';
      stopWatchdog();
      uninstallStats();
    }
  }

  function hideTime() {
    userDisabled = true;
    opts.enabled = false;
    if (clockTimer) {
      clearTimeout(clockTimer);
      clockTimer = 0;
    }
    stopWatchdog();
    uninstallStats();
    statsAt = 0;
    if (statsEl) statsEl.classList.remove('live');
    if (host) host.remove();
  }

  function boot() {
    if (window.top !== window.self) return; // 只给顶层页面，避免 iframe 里也来一份
    if (window.__WALL_HUD === false) return; // 页面显式关掉
    showTime();
  }

  window.showTime = showTime;
  window.hideTime = hideTime;

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot, { once: true });
  } else {
    boot();
  }
})();
