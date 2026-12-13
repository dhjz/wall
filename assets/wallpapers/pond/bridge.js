// 页面和外壳之间的桥：外壳存在时（window.ipc 有值）才有 window.wallpaper，
// 单文件 HTML 在浏览器里打开就是纯页面，没有这层东西。
(function () {
  if (!window.ipc || typeof window.ipc.postMessage !== "function") return;

  var on = !!window.__YANGYU_BOOT_WALLPAPER;
  var waiters = [];

  // 外壳铺好桌面 / 收回窗口之后调这个，页面据此改按钮文案、关掉只属于壁纸的入口
  window.__yangyuSetWallpaper = function (v) {
    on = !!v;
    waiters.slice().forEach(function (cb) {
      try { cb(on); } catch (err) { /* 单个回调炸了不影响别的 */ }
    });
  };

  window.wallpaper = {
    toggle: function () {
      window.ipc.postMessage("wallpaper:toggle");
      return Promise.resolve({ on: on });
    },
    state: function () {
      return Promise.resolve({ on: on });
    },
    onChange: function (cb) {
      if (typeof cb === "function") waiters.push(cb);
    },
  };
})();
