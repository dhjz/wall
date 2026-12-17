# wall · Rust + WebView2 动态桌面壁纸

把网页挂到 Windows 桌面图标**下层**，做成真正的动态壁纸：无边框、点击穿透、不抢焦点、不进 Alt+Tab。
看一眼就知道不是什么"全屏盖住桌面"的假壁纸——图标照样点、桌面右键照样出菜单。

```
托盘菜单  ──  打开设置 / 重新加载 / 暂停 / 静音 / 开机自启 / 打开壁纸目录 / 退出
设置窗口  ──  原生 HTML/CSS/JS，经 wry IPC 调 Rust
壁纸层    ──  每台显示器一个 WebView2 子窗口，SetParent 到 WorkerW
```

## 1. 功能

- 真·桌面壁纸层：`Progman` → `0x052C` → `WorkerW`，壁纸位于 `SHELLDLL_DefView`（图标容器）之后。
- 始终点击穿透：`WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`（不用 `WS_EX_LAYERED`，避免与 WebView2 子窗口合成冲突黑屏）。
- 多显示器：每个屏幕一个窗口，加载同一张壁纸，物理像素精确铺满。
- 便携：`config.json` 与 `wall.exe` 同目录，整个文件夹拷走即可用。
- 半守护：5 秒巡检 `WorkerW` 并重挂（explorer 重启可自愈）；15 秒 JS 心跳，WebView2 卡死/崩溃自动重建。
- 壁纸即网页：任意 HTML/CSS/JS/视频/WebGL，零构建，放进目录就能用。
- 开机自启：只写 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`，不需要管理员。
- 图标资源内置：`icons/wall.svg` 生成 exe ico 与托盘 RGBA，都编译进二进制，运行时不依赖外部文件。

### 1.1 怎么自己加一张壁纸（纯前端 · 完全离线）

**不用改代码、不用编译、不用联网**：在 `assets\wallpapers\` 下新建一个目录就行。

1. 托盘菜单 →「打开壁纸目录」，资源管理器会定位到 exe 同目录的 `assets\wallpapers\`（便携模式，跟着 exe 走）。
2. 新建一个文件夹，**文件夹名就是壁纸 id**：建议只用小写字母、数字、短横线（别用空格、斜杠、中文）。
3. 放一个 `index.html`（必需），可选放 `meta.json` 决定设置页里显示的名字：

```
assets\wallpapers\my-sky\
├─ index.html          必需，入口
├─ meta.json           可选：{"name": "我的星空", "author": "me", "description": "…"}
├─ style.css / main.js 可选，随便拆
└─ bg.png / bg.mp4 / font.woff2 …   可选，全部本地文件
```

4. 托盘 →「打开设置」，列表里立刻能看到它，点一下立即切换。**不用重启**：每次打开设置、或点设置页里的
   「重新加载」，都会重新扫描目录（响应里带最新的壁纸列表）；托盘「重新加载壁纸」只是让当前壁纸重新读一遍资源。

最小可用壁纸（复制进 `my-sky\index.html` 就能跑，含 DPR、resize 和 30fps 的省电写法）：

```html
<!doctype html>
<html lang="zh-CN">
  <head>
    <meta charset="utf-8" />
    <style>
      html, body { margin: 0; height: 100%; overflow: hidden; background: #04060e; }
      canvas { display: block; width: 100%; height: 100%; }
    </style>
  </head>
  <body>
    <canvas id="c"></canvas>
    <script>
      // 纯本地、零依赖：不联网、不用构建工具。
      const ctx = document.getElementById('c').getContext('2d');
      let w = 0, h = 0, dpr = 1;

      function resize() {
        w = innerWidth; h = innerHeight;
        dpr = Math.min(devicePixelRatio || 1, 1.5);   // 4K/多屏别把显存撑爆
        ctx.canvas.width = Math.round(w * dpr);
        ctx.canvas.height = Math.round(h * dpr);
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      }
      addEventListener('resize', resize);

      let last = 0;
      function frame(now) {
        requestAnimationFrame(frame);
        if (now - last < 31) return;                  // 30fps 足够，省一半 CPU
        last = now;
        const t = now / 1000;

        ctx.fillStyle = '#04060e';
        ctx.fillRect(0, 0, w, h);

        // ↓ 换成你自己的画面；图片/WebGL/视频都行
        const x = w * (0.5 + 0.3 * Math.cos(t * 0.2));
        ctx.fillStyle = 'rgba(120, 200, 255, 0.8)';
        ctx.beginPath();
        ctx.arc(x, h / 2, 40, 0, Math.PI * 2);
        ctx.fill();
      }

      resize();
      requestAnimationFrame(frame);
    </script>
  </body>
</html>
```

离线壁纸的硬约束（踩过就懂了）：

- **只引用本地相对路径**（`./bg.png`）。页面由 `http://wall.localhost/wp/<id>/index.html` 提供，
  等价于一个同源静态站点，`fetch('./data.json')`、ES module、字体都能用；但别引外网 CDN（离线时加载不出来，还会拖慢启动）。
- 支持的资源后缀：`html/css/js/mjs/json/svg/png/jpg/jpeg/webp/gif/ico/woff2/woff/ttf/mp4/webm/mp3`，其他后缀会当二进制流返回。
- **点击穿透**：壁纸窗口永远收不到鼠标/键盘事件，不要做交互式 UI。
- 视频/音频默认被静音（穿透窗口拿不到 autoplay 需要的用户手势）；真要出声得在设置里关掉「静音」。
- **不要**用 `prefers-reduced-motion` 关动画：系统开了「减少动画」时页面会命中它，壁纸直接静止（详见第 5 节）。
- 多显示器：每个屏幕一个窗口，各自按 `innerWidth/innerHeight` 布局；按物理像素铺满由程序负责，你只管画。
- 省资源三件套：`dpr` 上限 1.5、30fps 上限、把渐变/大贴图缓存起来别每帧新建（参考 `deep-space` 的做法）。
- 时钟 / 日期 / 本程序 CPU/内存是外壳统一注入的 HUD，壁纸页面**不用自带** DOM 和 CSS，加载后默认出现在右下角；
  要改位置或配色就调 `showTime({ position: 'top-left', theme: 'light' })`，不要就在页面脚本里写 `window.__WALL_HUD = false`。
  选项、`theme` 黑白含义和 `stats` 开关见第 5 节「壁纸包规范」。

视频壁纸就一行：

```html
<video autoplay loop muted playsinline src="./bg.mp4"
  style="position:fixed;inset:0;width:100%;height:100%;object-fit:cover"></video>
```

更细的规范（自定义协议、编码、HUD 细节）见第 5 节，壁纸不显示/黑屏看第 11 节故障排查。

## 2. 环境要求

| 项 | 要求 |
| --- | --- |
| 系统 | Windows 10 1809+ / Windows 11 |
| WebView2 运行时 | Evergreen Runtime（Win11 自带；Win10 多数已随 Edge 安装） |
| Rust | 1.92+（`wry 0.58` / `tao 0.38` / `tray-icon 0.28` 的 MSRV）。本机为 `M:\rust` 便携版 + `x86_64-pc-windows-gnu` |
| 链接器 | MinGW `gcc`（本机 `M:\msys64\ucrt64\bin`；也可用 `M:\rust\w64devkit\bin`）。换 MSVC 工具链亦可编译 |

本机当前环境（已实际编译通过）：

```
rustc 1.100.1 · stable-x86_64-pc-windows-gnu
CARGO_HOME  = M:\rust\.cargo
RUSTUP_HOME = M:\rust\.rustup
链接器       = M:\msys64\ucrt64\bin\gcc.exe
WebView2     = 155.0.4283.62
```

换一台机器时可二选一：

**A. 便携 GNU（与本机一致，免装 VS）**

```powershell
# 用 M:\rust\rust_setup.bat 把 rust.zip 解压到目标盘并写好环境变量
M:\rust\rust_setup.bat M
# 再准备一个 MinGW gcc（MSYS2 ucrt64 或 w64devkit）
winget install MSYS2.MSYS2
```

**B. 官方 MSVC**

```powershell
winget install Rustlang.Rustup
rustup default stable-x86_64-pc-windows-msvc
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

WebView2 运行时（Win10 若缺失）：`winget install Microsoft.EdgeWebView2Runtime`

## 3. 构建与运行

```powershell
cd N:\WEB5600\wall

cargo run                  # 开发：带 devtools
build.bat                  # 编译 + 打包（双击即可）
build.bat nopause          # 同上，不暂停（脚本/CI）
build.bat ziponly          # 跳过编译，只重新打包
```

`build.bat` 会自动定位 `M:\rust` 的 `CARGO_HOME/RUSTUP_HOME` 和 MinGW 链接器，产出 `dist\wall-portable.zip`。如果 `dist\wall\wall.exe` 正在运行，脚本会先结束本项目下的 `wall.exe` 进程再打包；`dist\wall\config.json` 会先备份再恢复，不会重置壁纸选择。

产物结构（zip 解压即用）：

```
wall-portable.zip
├─ wall.exe
├─ WebView2Loader.dll     # GNU 版动态依赖，必须随包（MSVC 版不需要）
├─ config.json
├─ README.md
└─ assets/
   ├─ settings/           # 设置页（原生前端）
   └─ wallpapers/         # 壁纸包
      └─ demo-neon/
```

> `wall.exe` 必须与 `assets\`、`WebView2Loader.dll` 同级；这是便携模式的硬约定。
> `build.ps1` 是等价的 PowerShell 版本（更适合 MSVC 工具链），二选一即可。

## 4. 使用

1. 运行 `wall.exe`，桌面立刻换成示例壁纸（`demo-neon`）。
2. 托盘图标右键 → **打开设置…**
3. 设置页里点任意壁纸卡片即时生效，写入 `config.json`。
4. 设置页右侧可调显示范围（全部 / 仅主屏 / 仅副屏）和“全屏时暂停”；显示范围变化会立即重建壁纸窗口。
5. 退出只能在托盘菜单里点 **退出 wall**；设置窗口点 × 只是隐藏。

## 5. 壁纸包规范

> 只想加一张壁纸？先看 **1.1 怎么自己加一张壁纸（纯前端 · 完全离线）**（三步 + 可复制的最小示例）。
> 本节补齐剩下所有规则。

在 `assets\wallpapers\` 下新建文件夹，就是一个壁纸包：

```
assets\wallpapers\my-wallpaper\
├─ index.html        # 必需
├─ meta.json         # 可选：{"name": "显示名"}
└─ 其他资源（css/js/图片/视频/字体…）
```

规则：

- 入口固定为 `index.html`，其余资源用**相对路径**引用（`./style.css`）。
- 页面由自定义协议 `http://wall.localhost/wp/<id>/…` 提供，`fetch`、ES module、字体都能用。
- 窗口是点击穿透的，页面里**永远收不到鼠标/键盘事件**，不要做交互式 UI。
- 有声音的视频/音频默认会被静音（穿透窗口拿不到 autoplay 需要的用户手势）；需要出声就在设置里关掉静音。
- 壁纸本来就该一直动，**不要**用 `prefers-reduced-motion` 关掉动画：系统开了「减少动画」时 Chromium 会命中这个媒体查询，壁纸会彻底静止（本机踩过）。需要省电就降帧率或降分辨率。
- 时钟 / 日期 / 占用由外壳注入：默认右下角、深色主题（白字），页面无需任何代码。可用
  `showTime({ position, theme, stats, margin, enabled })` 调整（位置四角，`theme: 'dark'|'light'`，
  `dark/black` = 白字、`light/white` = 黑字），或 `window.__WALL_HUD = false` 整块关掉。占用数据仍是
  `window.__wallStats({cpu, mem, sysCpu, sysMem})`（`cpu/mem` 为本程序占用，`sysCpu/sysMem` 为整机百分比），
  HUD 会自动链式接住页面已有的回调；20s 收不到推送自动隐藏占用行。
- 直接在浏览器里双击 `index.html` 预览时没有这层注入，也就没有 `showTime`；要在浏览器里看 HUD，
  手动把仓库里的 `src/inject/time.js` 用 `<script>` 引入即可。

内置壁纸：

| id | 名称 | 特点 |
| --- | --- | --- |
| `demo-neon` | 霓虹极光 | 最简 canvas 示例：极光色块 + 星点（时钟/占用由外壳 HUD 注入） |
| `deep-space` | 南极星空 | 以南天极为圆心的极地视角：南十字、大小麦哲伦云、煤袋星云 + 银河 + 偶发流星；整片天空缓慢自转；右下角时钟与进程占用由外壳 HUD 注入 |
| `lumen-ascii-rain` | ASCII 雨幕 | 静态机位的 WebGL2 字符雨：短促雨丝、自动冲击波与扫描线，无 UI 纯氛围 |
| `lumen-gravity-garden` | 引力花园 | 十八颗天体沿椭圆轨道缓慢编成一朵会呼吸的花，长曝光光丝与偶发彗星 |
| `lumen-liquid-sphere` | 液态球体 | WebGL2 流体球：阻尼晃动与毛细波驱动自由液面，数千发光示踪粒子随流场回旋 |
| `lumen-moonlit-fireworks` | 月夜焰火 | 月夜湖面上自动燃放的焰火，带辉光、烟雾与水面倒影 |
| `lumen-parametric-jellyfish` | 水母群 | 参数方程生成的水母群，钟形曲面与摆线触手随流场呼吸 |

每张 `lumen-*` 壁纸的 `index.html` 顶部脚本里都有一个 `CONFIG` 常量块，可直接改标题显示（`showTitle`，默认 `false`）、随机种子、起始时间、烟花频率、画质等参数；改完保存并重新加载壁纸即可生效。

`deep-space` 的天空是**一次性离屏烘焙**成一张圆形贴图（角色见 `main.js` 顶部注释）：
银河/暗尘/星尘/大小麦哲伦云全部画进贴图，逐帧只做「绕南天极旋转贴图 + 几十颗亮星闪烁」，
30fps 上限；帧率连续掉到 21ms 以上会先关流星，再降到 1.0 DPR，只降不升。
旋转一圈 9 分钟——能明显看出在转，又不会晃眼睛。

天文几何是真的：恒星用赤经/赤纬定位，银河按银道面的银纬算亮度，所以南十字、
大小麦哲伦云、煤袋的相对位置关系是对的（贴图按等距方位投影，极点居中，旋转即真实星空自转）。

最小示例：

```html
<!doctype html>
<html>
  <head><meta charset="utf-8" /><title>My Wallpaper</title></head>
  <body style="margin:0;background:#000">
    <canvas id="c" style="display:block;width:100vw;height:100vh"></canvas>
    <script src="./main.js"></script>
  </body>
</html>
```

视频壁纸可以直接用内置标签（记得 `loop muted playsinline`）：

```html
<video src="./loop.mp4" autoplay loop muted playsinline
       style="position:fixed;inset:0;width:100%;height:100%;object-fit:cover"></video>
```

## 6. 配置

`config.json`（与 exe 同目录，缺失时自动生成）：

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `wallpaper` | string | 当前壁纸包目录名 |
| `muted` | bool | 是否强制静音所有 `<video>/<audio>`，默认 `true` |
| `autostart` | bool | 开机自启（HKCU Run） |
| `pause` | bool | 暂停：隐藏壁纸窗口，省电 |
| `display_scope` | string | 壁纸显示范围：`all`（全部，默认）/ `primary`（仅主屏）/ `secondary`（仅副屏，所有非主屏）；未选中的屏幕不创建壁纸窗口 |
| `pause_on_fullscreen` | bool | 前台窗口铺满某块屏时暂停该屏壁纸，默认 `true`；只停渲染、保留进程，退出全屏约 1s 内恢复 |

运行日志写在同目录 `wall.log`（append，每次启动追加）。

## 7. 工作原理

```
tao 事件循环（主线程，独占全部 HWND/WebView）
├─ 每个显示器：tao Window（无边框、隐藏创建）
│    ├─ SetWindowLongPtr：去掉 POPUP/CAPTION，加 CHILD|VISIBLE
│    ├─ SetWindowLongPtr：加 NOACTIVATE|TRANSPARENT|TOOLWINDOW（点击穿透）
│    ├─ SetParent(hwnd, WorkerW) + SetWindowPos(显示器物理矩形, HWND_BOTTOM)
│    └─ wry WebView（自定义协议 wall:// → 本地文件）
├─ 设置窗口：普通 tao Window + wry WebView + IPC handler
├─ 托盘：tray-icon（菜单事件轮询 → 主线程处理）
├─ 1s 巡检：前台是否出现铺满某块屏的窗口 → 只暂停那块屏的壁纸（隐藏窗口 + WebView 不可见）
└─ 5s 巡检：WorkerW 变化 → 重挂；心跳缺失 → 重建
   同时采样本进程 + WebView2 子进程的 CPU/内存，推给壁纸页面（`window.__wallStats`）
```

`WorkerW` 定位（`src/desktop.rs`）：

1. `FindWindowW("Progman")`，向它发两次 `0x052C` 触发桌面创建壁纸层；
2. `EnumWindows` 找到含 `SHELLDLL_DefView` 的顶层窗口；
3. 取它之后的下一个顶层 `WorkerW`；取不到就退回该窗口，再退回 `Progman`。

### 图标

`icons/wall.svg` 是唯一源文件（圆角夜空瓦片 + 极光幕帘 + 星点），其余全是生成物：

```powershell
powershell -File icons\render-icons.ps1   # 需要 Chrome 渲染 SVG
```

| 产物 | 用途 |
| --- | --- |
| `icons\wall.ico` | 16 / 32 / 48 / 256 四个关键尺寸，`build.rs` 用 windres 编进 exe（约 105KB） |
| `icons\tray-64.rgba` | 64×64 原始 RGBA，`tray.rs` 里 `include_bytes!` 给托盘（运行时不依赖外部文件） |
| `icons\icon-*.png` | 预览/文档用 |

**为什么不是只嵌一张图**：Windows 会按场景挑最接近的尺寸——16（小图标/标题栏）、
20/24（125%/150% 缩放下的托盘和任务栏）、32（任务栏）、48（中图标）、256（大图标视图）。
只给一张 256 的话，其余都是缩放出来的，16px 会糊成一团；所以至少要 16/32/48/256 四个。

**为什么不塞满所有尺寸**：中间尺寸（20/24/40/64/128）由系统从最近的尺寸缩放，肉眼差别可以忽略。
另外小尺寸用经典 BMP 条目（每张 2–9KB），只有 256 用 PNG 压缩条目（windres 2.4x 和
Vista+ 资源管理器都支持），把这一项从 263KB 压到 92KB——整套图标 105KB，
exe 相比"7 个尺寸全 BMP"少长 250KB 左右。

`build.rs` 在构建时找 `windres`（`WINDRES` 环境变量 → MSYS2 常见路径 → PATH），
把 `icons\wall.rc`（图标 + VERSIONINFO 版本信息）编成 COFF 对象后用
`cargo:rustc-link-arg` 交给链接器。**找不到 windres 只打 warning**，exe 仍能构建（只是没有自定义图标）。

## 8. 内存与 CPU 优化（重点）

这是本项目最花时间的一块：**HUD 上看到的 400MB 多降到 100MB 左右，同时 CPU 也砍了一半**。

| 指标 | 优化前 | 现在 |
| --- | --- | --- |
| HUD 显示的内存 | 350–400 MB（旧口径） | **100–125 MB** |
| 空闲 CPU（2560×1440，12 核归一化） | 1.6% | **0.8%** |
| 渲染帧率 | 60 fps | 30 fps（星空转得很慢，看不出差别）|

> 先说实话：掉下去的 250MB 里**大部分是口径问题，不是真的省出来的**。
> 旧代码把每个进程的 `WorkingSetSize` 相加，WebView2 运行时共享的 DLL 页会在
> browser / gpu / renderer / utility 等 7 个进程里各算一遍，于是 100MB 的真实占用被报成 350MB。
> 剩下的才是真优化（约 20–30MB）和 CPU 的削减。下面两块分开讲。

### 8.1 口径：多进程应用不要 sum WorkingSetSize

- `WorkingSetSize` = 私有页 + 共享页。共享页在每个进程里都算一次 → 求和必然虚高。
- 要报"任务管理器那一列"，用 `PROCESS_MEMORY_COUNTERS_EX2.PrivateWorkingSetSize`
  （`src/procstat.rs`，一次 `GetProcessMemoryInfo` 就够，进程树里逐个求和）。
- 踩过的坑：一开始想用 `QueryWorkingSetEx` 逐页枚举 `Shared` 位自己算私有工作集，
  在这台机器上它返回成功但所有 `VirtualAttributes` 都是 0，白忙一场；EX2 计数器才是正路。
- 自己核对（应和 HUD 差 5% 以内）：

```powershell
$perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process
# 取 wall + 它的 msedgewebview2 子进程，按 pid 匹配后求 WorkingSetPrivate 之和
```

- 结论：这个数字不要再拿 `Get-Process` 的 `WorkingSet64` 或 `PrivateMemorySize64` 比，
  前者含共享页、后者是提交量（commit），都不是任务管理器显示的那个。

### 8.2 真实削减：把逐帧开销压到"一次 drawImage"

星空卡顿/占资源的根源是"每帧重画一切"。现在：

1. **天空烘焙成一张圆形贴图**（0.62 倍分辨率）：银河、暗尘、大小麦哲伦云、几千颗星尘
   全部只在 `resize()` 时画一次；逐帧只有 `drawImage(贴图)` + 30 颗亮星精灵（要闪烁）+ 流星。
   旧版每帧要给上千颗星各做一次 `drawImage`，还有每颗星的 JS 对象和相位，GC 压力也大。
2. **画布像素预算**：`PX_BUDGET = 5.5e6`，DPR 上限 1.5。backing store 是 4 字节/像素，
   3840×2160 × 1.5² ≈ 75MB —— 一块 4K 屏就能吃掉大半预算，多屏必须封顶。
3. **贴图尺寸与 DPR 解耦**：贴图只按"屏幕半径 × 0.62"，不跟 `devicePixelRatio` 走；
   2034×1145 的窗口贴图约 9MB，放大由 GPU 做。
4. **30fps 上限**：星空 9 分钟才转一圈，30fps 完全够；rAF 仍然按 60Hz 跑（用于测掉帧），
   但只有每 31ms 才真正重绘一次，CPU 直接腰斩。
5. **降级只降不升**：连续掉帧先关流星，再压 DPR 到 1.0；不回升，避免分辨率反复重建造成抖动。
6. **不引入 `windows` crate**：FFI 手写（`desktop.rs` / `procstat.rs`），少一个依赖、少一份代码；
   采样器只在主线程 5s tick 里跑，不开常驻线程/定时器。
7. **极光壁纸的同类处理**：4 个极光球预烘焙成 512px 精灵（逐帧只 `drawImage` 缩放）、
   暗角渐变缓存到 `resize()`、同样 30fps 上限。旧写法每帧 `createRadialGradient` ×4，
   在 Skia 里很贵——实测 CPU 从 2.5% 降到 1% 以下。

压不动的部分（别白费劲）：WebView2 的 browser 进程 50–60MB、renderer 40–60MB 是运行时底座，
单渲染进程已经是 WebView2 的下限；所以目标定成"私有工作集 < 150MB"，而不是"整棵树 50MB"。

## 9. 踩过的坑

按症状记录，方便以后再踩时快速定位：

**A. 壁纸完全静止（画面只有第一帧）**
- 症状：`document.visibilityState = visible`、`setInterval` 正常、`document.hidden = false`，
  但帧计数 `window.__frames` 一直是 0。
- 原因 1：系统开了"减少动画" → 页面命中 `prefers-reduced-motion: reduce`。
  壁纸类应用**不要**尊重这个查询，直接去掉静态分支（本机就是被这个坑掉的）。
- 原因 2：WebView2 的原生窗口遮挡检测。壁纸窗口常年待在 `WorkerW` 里、被各种窗口盖着，
  Windows 判定它被完全遮挡 → Chromium 直接停止出帧（`requestAnimationFrame` 一次都不回调）。
  解决：给 WebView2 加

  ```
  --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion
  --disable-backgrounding-occluded-windows
  --disable-renderer-backgrounding
  --disable-background-timer-throttling
  ```

  注意 `--disable-features` 会**整体覆盖** wry 的默认值：默认项（去迷你菜单 / SmartScreen）
  和 `--autoplay-policy=no-user-gesture-required` 都必须自己补回去。
  另外同一个 user data 目录的所有 WebView 参数必须一致，所以设置窗口也传同一组参数。

**B. 内存数字虚高** → 见 8.1。

**C. `config.json` 带 BOM，改了壁纸却不生效**
- 编辑器或 `Set-Content -Encoding UTF8` 写出的文件带 UTF-8 BOM，`serde_json` 直接解析失败，
  `load_or_init()` 静默回退默认壁纸（日志只有一行 `config.json 解析失败`）。
- 处理：读取时 `trim_start_matches('\u{feff}')`，`meta.json` 同样要剥。
- 写配置测试时用 `[IO.File]::WriteAllText($p, $json, (New-Object Text.UTF8Encoding($false)))`。

**D. 构建时会保留 `dist\wall\config.json`**
- `build.bat` / `build.ps1` 会先备份再恢复，不会把用户选的壁纸重置回默认；想恢复默认就删掉它再构建。
- 测试顺序仍然是"先构建 → 再写 config → 再启动"，否则你看到的还是上一个壁纸。

**E. 用 `evaluate_script` 查 DOM 时要等页面加载完**
- 刚创建 WebView 就查询，会拿到"CSS 没生效 / 时钟还是 `--:--` / `styleSheets.length = 0`"的假象
  （页面还在解析）。隔 10s 再查，或直接看 `window.__frames` 是否在涨。
- HUD 在外壳注入的 Shadow DOM 里（`#wall-hud`），`document.querySelector('.clock')` 找不到；
  要查用 `document.getElementById('wall-hud').shadowRoot.querySelector('.clock')`。

**F. 用 `PrintWindow` 抓不到 HUD**
- 对 `Chrome_RenderWidgetHostHWND` 调 `PrintWindow`，只能拿到 canvas 图层，
  DOM 文字层（时钟/日期/CPU 行）是空的——别拿它判断 HUD 有没有显示。
  验证方法：把前台窗口临时隐藏（`ShowWindow(SW_HIDE)`）后抓屏，再恢复。

**G. 星空出现放射状条纹 / 接缝**
- 把噪声写在极坐标 `(赤经, 极距)` 里：极点处所有角度挤在一起 → 放射纹；
  赤经 0h 处不连续 → 贴图旋转时接缝跟着转，非常显眼。
- 改成球面 3D 值噪声（对赤道单位向量取样），极点与赤经接缝都天然连续。

**H. 暗尘画成黑色"鱼骨"**
- 用 `destination-out` + 一串椭圆擦除，会在银河上留下清晰的椭圆边缘。
- 改成逐像素算银纬 + 噪声，直接乘在亮度上（`dens *= 1 - 0.9*dust`），暗缝才自然。

**I. 旋转贴图露出四角**
- 贴图必须**圆形**（旋转不变），并且做径向淡出；方形贴图旋转 45° 后四角会扫进画面，
  出现黑边或贴图边界。
- 圆的半径 = 到视口最远角的距离（+3% 余量），这样任何角度都盖满视口。

**J. 极点视角"半边空"**
- 南天极居中时，银河（离极点 27°~90°）本来就在绕着画面边缘走，构图必然偏一侧。
  不要为了"填满"把极点挪到画面外——挪了之后圆盘就盖不住视口了。
  靠旋转方向、初始赤经 `RA0` 和带子亮度分布来调，转起来之后构图会自然变化。

## 10. 已知限制

- **分辨率/缩放/显示器热插拔不会自动重建**（半守护的取舍）：会写日志并在托盘提示，重启 `wall.exe` 生效。
- 少数被深度定制的系统（第三方桌面/美化工具接管了 `Progman`）可能找不到 `WorkerW`，此时会降级挂载，壁纸可能被图标遮挡或显示在错误层级。
- 单实例互斥体用 `Local\` 命名空间：同一登录会话内单开，不同用户会话各自开一份。
- 未做代码签名，首次运行会有 SmartScreen 提示（"更多信息 → 仍要运行"）。
- 壁纸进程和所有 WebView 都归 `wall.exe`，任务管理器里会看到 `msedgewebview2.exe` 子进程，属正常。
- GNU 编译产物依赖同目录的 `WebView2Loader.dll`（`build.bat` 自动带上）；MSVC 编译产物不需要。
- 壁纸页里的 `CPU x.x% · NNN MB` 由 Rust 端每 5 秒采样一次，统计范围是本进程 + 全部 WebView2 子进程（口径和优化过程见第 8 节）；下一行 `系统 CPU x.x% · 内存 xx%` 是整机占用百分比。
- HUD 由外壳统一注入，默认每张壁纸都有（`pond` 自带时区时钟，显式关掉了）；切壁纸后占用读数会在下一次 5s 推送时接上。

## 11. 故障排查

| 现象 | 先看这里 |
| --- | --- |
| 启动后没反应 | `wall.log`；多半是已有实例（单实例互斥）或 WebView2 运行时缺失 |
| 提示找不到 WebView2Loader.dll | 用了 GNU 版编译产物却漏拷 `WebView2Loader.dll`，重新跑 `build.bat` 或手动放到 exe 旁 |
| 壁纸不显示 / 被图标盖住 | 日志里 `WorkerW = 0x0` 说明没找到壁纸层，检查是否有桌面美化软件接管 |
| 壁纸黑屏、不刷新 | 删掉 `config.json` 重开；日志里找 `心跳缺失` / `重建全部壁纸窗口` |
| 设置页空白 | devtools（`cargo run` 时 F12）看 `http://wall.localhost/settings/index.html` 是否 404 |
| 换壁纸没反应 | 壁纸目录必须在 `assets\wallpapers\<id>\index.html`，且 id 不含斜杠 |

## 12. 编译状态

**已验证**：`cargo build --release` 在本机通过（rustc 1.100.1 / `x86_64-pc-windows-gnu` / MSYS2 ucrt64 gcc），产出的 `dist\wall-portable.zip` 可正常启动，日志显示 `WorkerW = 0x…`、壁纸窗口 `2560x1440` 创建成功。

改动源码后重新打包：

```powershell
build.bat            # 或 build.bat nopause
```

切换到 MSVC 工具链也无需改代码，只要 `cargo build --release` 时 `link.exe` 可用即可。

## 13. 目录

```
src/
  main.rs             入口、事件循环、App 状态机、IPC 路由、巡检
  config.rs           Config 读写（原子写）、壁纸包扫描
  desktop.rs          WorkerW 查找、样式改造、SetParent、单实例、DPI
  wallpaper.rs        显示器 → 壁纸窗口 → WebView
  settings_window.rs  设置窗口 + IPC handler
  tray.rs             托盘菜单与图标
  autostart.rs        HKCU Run 读写
  protocol.rs         自定义协议与 MIME
  procstat.rs         CPU / 私有工作集采样（手写 FFI）
  watchdog 逻辑        内嵌在 main.rs 的 tick 里（5s 巡检 / 15s 心跳）
assets/
  settings/           设置页（原生前端）
  wallpapers/         壁纸包
icons/
  wall.svg            图标源文件
  wall.ico            exe 图标（16/32/48/256）
  wall.rc             windres 资源脚本（图标 + 版本信息）
  tray-64.rgba        托盘图标（原始 RGBA）
  render-icons.ps1    SVG → ico / png / rgba
build.rs              用 windres 把 wall.rc 链接进 exe
```
