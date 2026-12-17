// 设置页 <-> Rust 通信。请求走 window.ipc.postMessage，回包走 window.__wall.onReply。
(() => {
  const el = {
    grid: document.getElementById('grid'),
    root: document.getElementById('root'),
    version: document.getElementById('version'),
    mute: document.getElementById('sw-mute'),
    pause: document.getElementById('sw-pause'),
    fullscreen: document.getElementById('sw-fullscreen'),
    scope: document.getElementById('sel-scope'),
    autostart: document.getElementById('sw-autostart'),
    reload: document.getElementById('btn-reload'),
    folder: document.getElementById('btn-folder'),
    close: document.getElementById('btn-close'),
    toast: document.getElementById('toast'),
  };

  const state = {
    wallpaper: '',
    muted: true,
    autostart: false,
    pause: false,
    pauseOnFullscreen: true,
    displayScope: 'all',
    monitorCount: 0,
    wallpapers: [],
    root: '',
    version: '',
  };

  let toastTimer = 0;

  function toast(text) {
    el.toast.textContent = text;
    el.toast.classList.add('show');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.toast.classList.remove('show'), 2200);
  }

  function send(cmd, extra) {
    const payload = Object.assign({ cmd }, extra || {});
    if (window.ipc && window.ipc.postMessage) {
      window.ipc.postMessage(JSON.stringify(payload));
    } else {
      toast('IPC 不可用（请从 wall 设置窗口打开）');
    }
  }

  function escapeHtml(s) {
    return String(s).replace(/[&<>"']/g, (c) => ({
      '&': '&amp;',
      '<': '&lt;',
      '>': '&gt;',
      '"': '&quot;',
      "'": '&#39;',
    })[c]);
  }

  // 用 id 哈希生成稳定渐变色，免去缩略图文件。
  function gradientFor(id) {
    // 星空壁纸给一个像样的夜空缩略图，别用哈希出来的随机色。
    if (id === 'deep-space') {
      return 'radial-gradient(120% 95% at 68% 22%, rgba(150,172,240,.5), rgba(30,38,80,.55) 46%, rgba(4,6,14,0) 78%), linear-gradient(158deg, #0b1328 0%, #05070f 72%)';
    }
    let h = 0;
    for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) % 360;
    const h2 = (h + 58) % 360;
    return `linear-gradient(135deg, hsl(${h} 72% 52%), hsl(${h2} 68% 38%))`;
  }

  function render() {
    el.version.textContent = state.version ? 'v' + state.version : '';
    el.root.textContent = state.root || '-';
    el.mute.checked = !!state.muted;
    el.pause.checked = !!state.pause;
    el.fullscreen.checked = state.pauseOnFullscreen !== false;
    el.autostart.checked = !!state.autostart;

    const noSecondary = Number(state.monitorCount || 0) < 2;
    const secOpt = el.scope.querySelector('option[value="secondary"]');
    if (secOpt) {
      secOpt.disabled = noSecondary;
      secOpt.textContent = noSecondary ? '仅副屏（无副屏）' : '仅副屏';
    }
    el.scope.value = state.displayScope || 'all';

    const list = Array.isArray(state.wallpapers) ? state.wallpapers : [];
    el.grid.innerHTML = '';

    if (!list.length) {
      const empty = document.createElement('div');
      empty.className = 'hint';
      empty.textContent = '没有找到壁纸包。把壁纸文件夹放进上面列出的目录后点“重新加载”。';
      el.grid.appendChild(empty);
      return;
    }

    for (const wp of list) {
      const active = wp.id === state.wallpaper;
      const card = document.createElement('div');
      card.className = 'card' + (active ? ' active' : '');
      card.innerHTML = `
        <div class="thumb" style="background:${gradientFor(wp.id)}">
          <span class="glyph">◐</span>
        </div>
        <div class="card-body">
          <div style="min-width:0">
            <div class="card-title">${escapeHtml(wp.name || wp.id)}</div>
            <div class="card-sub">${escapeHtml(wp.id)}</div>
          </div>
          ${active ? '<span class="pill">使用中</span>' : ''}
        </div>`;
      card.addEventListener('click', () => {
        if (wp.id !== state.wallpaper) send('set', { id: wp.id });
      });
      el.grid.appendChild(card);
    }
  }

  window.__wall = {
    onState(s) {
      if (!s) return;
      Object.assign(state, s);
      render();
    },
    onReply(payload) {
      if (!payload) return;
      if (payload.ok === false) {
        toast(payload.error || '操作失败');
        return;
      }
      if (payload.state) Object.assign(state, payload.state);
      render();
    },
  };

  el.mute.addEventListener('change', () => send('mute', { value: el.mute.checked }));
  el.pause.addEventListener('change', () => send('pause', { value: el.pause.checked }));
  el.fullscreen.addEventListener('change', () => send('fullscreenPause', { value: el.fullscreen.checked }));
  el.scope.addEventListener('change', () => send('scope', { value: el.scope.value }));
  el.autostart.addEventListener('change', () => send('autostart', { value: el.autostart.checked }));
  el.reload.addEventListener('click', () => send('reload'));
  el.folder.addEventListener('click', () => send('openFolder'));
  el.close.addEventListener('click', () => send('close'));

  send('init');
})();
