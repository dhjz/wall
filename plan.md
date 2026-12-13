# 实施计划：Rust + WebView2 动态桌面壁纸（wall）

> 状态：已确认。形态 = 真·动态桌面壁纸（WebView 挂到桌面图标下层 WorkerW）。
> 目标目录：`N:\WEB5600\wall`（空目录，全新工程）。

## 一、已对齐的设计决策

| # | 维度 | 结论 |
|---|---|---|
| 1 | 产品形态 | 真·动态桌面壁纸：WebView 窗口 `SetParent` 到 `WorkerW`，位于桌面图标下层 |
| 2 | 运行时框架 | 裸 `wry 0.58` + `tao 0.38`，自管 HWND 与事件循环（不用 Tauri） |
| 3 | 壁纸内容 | 本地 HTML 资源包目录（`index.html` + 资源），离线加载 |
| 4 | 控制面 | 托盘菜单 + 独立设置窗口（正常窗口），设置页经 wry IPC 调 Rust |
| 5 | 鼠标行为 | 始终点击穿透：`WS_EX_TRANSPARENT \| WS_EX_NOACTIVATE \| WS_EX_TOOLWINDOW`（不用 `WS_EX_LAYERED`，避免与 WebView2 子窗口合成冲突黑屏） |
| 6 | 多显示器 | 所有屏同一壁纸：枚举显示器，每屏一个窗口加载同一 URL |
| 7 | 持久化 | 便携模式：`config.json` 与 exe 同目录，原子写入；自启写 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` |
| 8 | 异常恢复 | 半守护：explorer 重启自动重挂、WebView2 崩溃自动重建；分辨率/DPI 变化仅日志 + 托盘提示手动重启 |
| 9 | 构建交付 | `x86_64-pc-windows-gnu`（本机 `M:\rust` 便携 Rust + MinGW gcc，MSVC 亦可），`build.bat` 产出 `wall-portable.zip`（exe + WebView2Loader.dll + assets + 默认配置） |
| 10 | 设置页栈 | 原生 HTML/CSS/JS，零构建步骤 |

### 代定的低风险默认值

- 单实例：`CreateMutexW("Local\\wall-portable-single")`（同会话单开，普通用户可创建），重复启动直接退出并写日志。
- 默认静音：`--mute-audio`。穿透窗口永远拿不到用户手势，WebView2 autoplay 策略必然拦截有声播放。
- 设置窗口点 × 只隐藏不退出；退出只从托盘菜单走。
- 资源加载走 wry 自定义协议 `http://wall.localhost/`（而非 `file://`），规避 `file://` 下 fetch/相对路径/跨目录限制。
- 不注入帧率限制，依赖 WebView2 自身 occlusion 省电。

## 二、环境前提与现状核查

- 目标目录 `N:\WEB5600\wall`：空，无历史代码。
- WebView2 运行时：已安装（`155.0.4283.62`）。
- Node：v22.20.0 / npm 10.9.3（本项目设置页零构建，仅备用）。
- **Rust 工具链**：编写时未安装；现已就绪于 `M:\rust`（rustc 1.100.1，`x86_64-pc-windows-gnu`），链接器用 `M:\msys64\ucrt64\bin\gcc.exe`。
- **MSVC**：未安装，也不需要（走 GNU 工具链）。

→ 构建直接运行 `build.bat`；脚本会自动设置 `CARGO_HOME/RUSTUP_HOME/PATH`。

## 三、文件改动清单（全部新建）

```
N:\WEB5600\wall\
├─ Cargo.toml                 依赖：wry/tao/tray-icon/serde/serde_json/anyhow/log
├─ build.bat                  主打包脚本（自动定位 Rust/MinGW → 编译 → 组装 dist → zip）
├─ build.ps1                  等价的 PowerShell 版打包脚本
├─ README.md                  环境搭建、使用说明、已知限制
├─ .gitignore                 target/ dist/
├─ config.default.json        默认配置模板
├─ assets/
│  ├─ settings/index.html     设置页：壁纸网格、当前壁纸、静音、自启、重载
│  ├─ settings/style.css
│  ├─ settings/app.js         IPC 封装：postMessage(JSON) + 接收 evaluate_script 回包
│  └─ wallpapers/demo-neon/   示例壁纸包（canvas 动态背景，验证渲染与性能）
│     ├─ index.html
│     ├─ style.css
│     └─ main.js
└─ src/
   ├─ main.rs                 入口：DPI 感知、单实例、事件循环、UserEvent 调度、启动装配
   ├─ config.rs               Config 结构、exe 同级路径、读/原子写、默认值合并、壁纸目录扫描
   ├─ desktop.rs              Win32：Progman→0x052C→找 SHELLDLL_DefView 兄弟 WorkerW、SetParent、样式改造、显示器枚举
   ├─ wallpaper.rs            每显示器 WallpaperWindow：创建 tao 窗口→挂 WorkerW→建 wry WebView→定位到显示器物理矩形
   ├─ settings_window.rs      设置窗口创建 + IPC 命令路由（list/set/reload/autostart/mute/open-folder）
   ├─ tray.rs                 tray-icon 菜单（设置/重新加载/静音勾选/开机自启勾选/退出）与事件转 UserEvent
   ├─ autostart.rs            HKCU Run 键读/写/删（带引号的 exe 全路径）
   ├─ protocol.rs             自定义协议：/settings/* 与 /wp/{id}/* 映射到 assets 与壁纸目录，路径穿越防护
   └─ （巡检）                 内嵌在 main.rs 的 tick：每 5s 校验 parent==当前 WorkerW 否则重挂；每 15s JS 心跳，缺失则重建
```

## 四、关键实现要点

1. **WorkerW 挂载顺序**：`FindWindowW("Progman")` → `SendMessageTimeoutW(progman, 0x052C, 0, 0)`（两次）→ `EnumWindows` 找含 `SHELLDLL_DefView` 子窗口的顶层窗口 → `FindWindowExW(None, that, "WorkerW", None)` 取兄弟 WorkerW。找不到时降级到 Progman 本身并写日志。
2. **样式改造先于建 WebView**：清 `WS_CAPTION|WS_THICKFRAME|WS_SYSMENU|WS_POPUP`，加 `WS_CHILD|WS_VISIBLE|WS_CLIPCHILDREN|WS_CLIPSIBLINGS`，再加 `NOACTIVATE|TRANSPARENT|TOOLWINDOW`，最后 `SetWindowPos(monitor_rect, HWND_BOTTOM, SWP_NOACTIVATE|SWP_FRAMECHANGED|SWP_SHOWWINDOW)`。
3. **有声播放**：穿透窗口拿不到手势，用 `WebViewBuilder::with_autoplay(true)` 放开策略，再由注入脚本按 `muted` 配置强制 `<video>/<audio>` 静音（桌面级无浏览器参数入口，故不依赖 `--mute-audio`）。
4. **事件循环单线程约束**：所有 HWND/WebView 操作都走主线程；巡检用 `ControlFlow::WaitUntil` 驱动（每 5s 一次 `NewEvents(ResumeTimeReached)`），不额外开线程碰窗口。
5. **IPC 回包**：Rust 侧 `evaluate_script` 调 `window.__wall.onReply({...})`；请求用 `window.ipc.postMessage(JSON.stringify(...))`，`with_ipc_handler` 解析后转 UserEvent。

## 五、风险点与验证方式

| 风险 | 影响 | 处置/验证 |
|---|---|---|
| 本机无 rustc/cargo/MSVC，本次无法编译验证 | 交付物可能首次编译报错 | README 写明 rustup + VS Build Tools；装好后执行 `build.ps1`，按报错修 |
| Win11 桌面窗口结构差异，`WorkerW` 可能找不到 | 壁纸不显示或覆盖图标 | 三级降级（WorkerW → Progman → 置底普通窗口）+ 托盘气泡提示；验证：任务管理器重启 explorer 后仍能挂上 |
| WebView2 被 `SetParent` 后不刷新/黑屏 | 核心体验失效 | 关闭 occlusion + layered + watchdog 心跳重建；验证：连续切换壁纸 20 次、休眠唤醒各 1 次 |
| 双屏不同 DPI 下窗口错位 | 副屏留白/溢出 | 进程级 `PER_MONITOR_AWARE_V2` + 一律用物理像素矩形；验证：100%/150% 混合缩放 |
| 穿透窗口无法交互导致误判"卡死" | 体验误解 | README 说明 + 托盘"重新加载" + 设置页切换立即生效 |
| 便携模式下 exe 被移动 | 自启注册表路径失效 | 每次启动校验并纠正 Run 值；验证：移动目录后重启软件看注册表 |

### 验收清单

- `cargo build --release` 通过。
- 桌面图标可点、桌面右键正常、壁纸动画在图标下层。
- 设置页切壁纸即时生效且 `config.json` 落盘。
- 结束 `explorer.exe` 后 10s 内自动恢复。
- 结束 `msedgewebview2.exe` 后 15s 内重建。
- 勾选自启后注册表值正确。
- 双屏铺满无留白。

## 六、实现状态（已落盘）

源码、资源、构建脚本与文档均已按本计划生成：

```
Cargo.toml  build.ps1  README.md  .gitignore  config.default.json  plan.md
src/{main,config,desktop,wallpaper,settings_window,tray,autostart,protocol}.rs
assets/settings/{index.html,style.css,app.js}
assets/wallpapers/demo-neon/{index.html,style.css,main.js,meta.json}
```

与计划的偏差（均为工程上更稳的选择）：

| 偏差 | 原因 |
|---|---|
| 托盘图标运行时用代码画渐变圆，不再需要 `assets/icons/tray.ico` | 少一个二进制资源，`build.ps1` 不用处理 ico |
| 巡检不开独立线程，内嵌主循环 tick（`ControlFlow::WaitUntil` + 5s/15s 心跳） | 避免跨线程碰 HWND/WebView，事件循环天然串行 |
| 去掉 `WS_EX_LAYERED` | 分层窗口与 WebView2 子窗口合成易黑屏；穿透由 `WS_EX_TRANSPARENT` 单独保证 |
| 单实例改用 `Local\wall-portable-single` | `Global\` 命名对象在普通用户下可能创建失败 |
| 有声播放不依赖浏览器命令行参数 | 改用 `with_autoplay(true)` + 注入脚本按 `muted` 强制静音 |

**验证结果**：已在本机用 `M:\rust` 的 `rustc 1.100.1 / x86_64-pc-windows-gnu` + MSYS2 ucrt64 gcc 实际编译通过，产出 `dist\wall-portable.zip`（约 0.82 MB）并冒烟启动成功（日志：`WorkerW = 0x2062c`，壁纸窗口 `2560x1440 @ (0,0)`，1 个显示器窗口）。

交付脚本补充：

| 文件 | 作用 |
|---|---|
| `build.bat` | 主打包脚本：自动定位 `M:\rust` 的 CARGO_HOME/RUSTUP_HOME 与 MinGW、`cargo build --release`、组装 `dist\wall`、压缩 zip。支持 `nopause` / `ziponly` |
| `build.ps1` | 等价 PowerShell 版（更适合 MSVC 工具链） |

GNU 编译产物动态依赖 `WebView2Loader.dll`，`build.bat` 会从 cargo registry 的 `webview2-com-sys\x64\` 自动拷进包内；MSVC 产物不需要。

编译期实际修掉的问题只有一个：`tao` 的 `WindowEvent` 是 `#[non_exhaustive]`，模式匹配需补 `..`（`src/main.rs`）。


## 七、deep-space 壁纸（南极星空）与占用统计（已完工）

- 壁纸包 `assets/wallpapers/deep-space/`（id `deep-space`，名称「南极星空」）：以南天极为圆心的极地视角，
  恒星按赤经/赤纬定位，银河按银道面银纬算亮度，所以南十字、指极星、大小麦哲伦云、煤袋的位置关系是对的。
- 天空一次性烘焙成一张圆形贴图（0.62 倍），逐帧只做「绕南天极旋转贴图 + 亮星闪烁 + 偶发流星」，
  30fps 上限；旋转一圈 9 分钟。掉帧单向降级：先关流星，再压到 1.0 DPR。
- 两个「看起来静止」的坑：
  1. 页面用 `prefers-reduced-motion` 关动画 → 本机系统开了「减少动画」，壁纸直接静止。已去掉这个分支（壁纸必须一直动）。
  2. 壁纸窗口长期被别的窗口盖着，WebView2 的原生遮挡检测会让 `requestAnimationFrame` 一次都不回调
     （页面自报 `document.visibilityState = visible`）。`wallpaper.rs` 用
     `--disable-features=CalculateNativeWinOcclusion` 等参数关掉遮挡检测和后台节流后，动画才恢复（实测 30fps、`window.__frames` 持续增长）。
- 新增 `src/procstat.rs`：手写 FFI（Toolhelp32 建 pid 树 + BFS 子树，`GetProcessTimes` 算 CPU，
  `GetProcessMemoryInfo` 取 `PROCESS_MEMORY_COUNTERS_EX2.PrivateWorkingSetSize`），包含本进程与全部 WebView2 子进程，按逻辑核心归一化，5s 一次。
- 内存口径换成「私有工作集」（= 任务管理器「内存」列）；此前对 `WorkingSetSize` 求和会把共享 DLL 页在每个子进程里重复计入，虚高到 ~350MB。
- 本机实测（2560x1440，125% 缩放）：CPU 0.8-0.9%（30fps 动画），内存 100-125 MB，与任务管理器一致。
- 主进程每 5s 通过 `evaluate_script` 推 `{cpu,mem}` 给壁纸页（HUD 显示 `CPU 0.8% · 108 MB`），20s 收不到推送自动隐藏。
- 稳定性：`config.rs` / `meta.json` 读取容忍 UTF-8 BOM，否则会静默回退默认壁纸。
- 截图：`dist/shots/{wide,ultrawide,portrait}.png` 为三比例渲染校验，`dist/shots/final2.png` 为真机桌面。