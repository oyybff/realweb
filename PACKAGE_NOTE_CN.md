# RealWeb v0.0.4 RC4 Native Cursor 实验源码包说明

本包以 RC3 ViewportFix 为基础，加入游戏侧独立光标绘制。**这是实验源码候选，不是可直接安装的成品包。** `dist/` 中的 EXE/ASI 是 RC3 旧二进制，必须先在 Windows 重新编译，再进入 GTA VI 实机回归。

详细实现、延迟边界和验收清单见 `RC4_NATIVE_CURSOR_REFACTOR_CN.md`。

---

## 当前 RC4 修改
- Host 收到 ASI `native_mouse` 时先更新最新光标快照，再异步走既有 CDP 输入队列。
- Host 每个游戏 `tick` 只向 Luau 发送一份最新光标快照，避免高频采样事件堆积。
- Luau 在手机 Render Target 的网页帧上叠加独立光标；网页适配器不再绘制 DOM 光标。
- 可见光标不再等待 CDP 完成或下一张网页截图；仍受游戏帧率约束，预期存在最多一帧交接延迟。
- 网页 hover/点击命中依旧依赖 CDP/WebView2，不等同于网页内容反馈也已零延迟。
- 未执行 Windows 编译、Rust 测试或 GTA VI 实机测试；`dist` 二进制仍为 RC3，必须重编。

---

## 历史阶段记录（RC2 / RC1）

> **以下为 RC2/RC1 历史记录，仅用于追溯，不代表 RC4 当前行为。**
> 本文保留开发各阶段的记录，其中出现的“17 项/18 项单测”、旧版截图性能数据、旧配置和旧验证结论均已被后续实现取代。v0.0.4 RC1 当前状态与验收结果请以发行包内的 README_安装说明.txt、NOTICE.md、REVISION_SUMMARY_CN.md 和 dist/BUILD_STATUS_CN.txt 为准：v0.0.4 RC1 源码包含 26 项单元测试（23 项基线 + 3 项 R 去重测试），测试通过情况以 Windows 构建日志为准；采集采用 CDP screencast（收到帧立即 ACK、只保留最新帧、由游戏 tick 消费），并在无有效帧或连续错误尺寸帧达到阈值时回退 CapturePreview。

## CDP screencast 采集（保持 1035×1809，2026-12-29）
- 正常游戏模式改用 WebView2 CDP `Page.startScreencast` 推帧（JPEG 质量 80，maxWidth/maxHeight 1035×1809，分辨率未动）；`--render` 预览继续用 `CapturePreview`。
- ACK 与取帧策略（当前实现）：事件回调收到 screencast 帧后立即调用 `Page.screencastFrameAck` 确认，不等待游戏 tick 消费；同时只把最新一帧保存为待绘制帧，由游戏 tick 来取走并解码。因为 ACK 不等消费，Chromium 可能产出比游戏消费更快的帧，所以必须依赖“只保留最新帧、旧帧直接丢弃”的队列策略。无 tick 探针仍可直接消费。页面静止时不产生帧。回退规则：启动后 1.8 秒没有有效帧，或已有有效帧后从第一张错误尺寸帧起连续 1.8 秒没有新有效帧，自动回退 `CapturePreview`。
- 事件回调内改用异步 `cdp_call_async`（不泵消息），避免在 WebView2 事件回调里同步等 CDP 回包导致 ack 卡死。
- [历史阶段数据] 本机 1035×1809 探针：连续指针移动基准 21.3 → 34.0 fps（受输入约 31Hz 限制）；8ms 间隔 150 次页面变化产出 150 帧 = 64.2 fps；带每帧 tick 同步 150 tick 产出 136 帧 = 57.9 fps；点击探针通过，18 项单测通过。游戏内 VISE 解码表现待实机确认（历史阶段记录）。当前发布说明记录的最新探针数据为约 43 fps / 带 tick 同步约 58 fps；源码包含 23 项单元测试，测试通过情况以 Windows 构建日志为准。

## 手机帧率同步游戏帧（2026-12-29）
- Luau 每画完一帧手机画面就向 Host 发一次 `{"t":"tick"}`；Host 收到首个 tick 后改为按游戏 tick 驱动采集：每个游戏帧最多采集一次，采集中到来的 tick 合并，手机画面不绘制（暂停/关闭/未举手机）时停止采集。探针或启动初期未收到 tick 时保持原来的按时间采集，兼容现有探针。
- Host 的 stdin 线程收到 Luau/插件消息后立即唤醒 UI 线程，不再等下一次 4ms 定时器。
- 本地探针验证：50ms 间隔连续发 40 个 tick 正好产出 40 帧；停止发 tick 后帧数不再增加。游戏内体感待确认（该节为历史阶段记录，v0.0.3 实机验收以发布说明为准）。

## ESC 崩溃修复与帧解码优化（2026-12-29）
- 普通模式下 RealWeb 打开时按 ESC：原生 ASI 键盘回调拦截并 `blockGameKey(VK_ESCAPE)`，不再触发 GTA6 暂停菜单（此前由此进入 `larp-image+0x4D9F055` 崩溃），改由 Host 发送 `return_home` 关闭 RealWeb 回到手机桌面；原生键鼠接管模式下 ESC 仍按网页 Escape 转发给页面并屏蔽游戏输入。
- VISE C 插件 `on_key` 同步增加普通模式 ESC → `return_home` 备用路径。
- [后续候选行为变更] v0.0.4 Native Input / Navigation 候选将原生键鼠模式 ESC 从“发送网页 Escape”改为 Host 调用 WebView2 `GoBack()`；以新版安装说明和 CHANGELOG 的候选说明为准。
- Luau 运行时改为只保留最新待加载帧，每个渲染 tick 最多调用一次 `picture_load`，不再把排队中的旧帧全部 JPEG 解码，减少 7.5MB RGBA 无效解码。
- Host 帧去重哈希从 SipHash 改为 FNV-1a，降低 UI 线程每帧哈希开销。
- [历史阶段数据] 本版已用新编译的 `phone-kit.asi`、`PhoneKitNativeInput.asi`、`phone-kit-host.exe`、`phone_kit_runtime.luau` 覆盖游戏目录与 `dist/`；17 项单测和本地 Host 探针通过，ESC 实机效果待进游戏确认。

## 响应速度优化（2026-12-29）
- 原生输入 ASI：鼠标状态从“每个游戏帧采样一次（WAIT(0)，约 22Hz）”改为独立的 4ms 线程采样（约 250Hz）；键盘仍由 ViceHook 回调即时发送。
- Host：管道轮询 8ms→2ms；管道收到输入立即 `PostMessage` 唤醒 UI 线程（不再等 16ms WM_TIMER）；UI 定时器 4ms + 1ms 系统计时精度；CapturePreview 完成后立即调度下一帧。
- Host：同一批内的纯鼠标移动合并到最新位置，按键按下/抬起边沿全部保留；页面光标消息先于同步 CDP 调用发送；移除每条 `native_mouse` 的命令日志写入。
- [历史阶段数据] 本地 Host 基准：连续移动指针时输出帧约 18.7→21.9 fps（约 +17%）；17 项单测及手机/桌面/外部网页点击探针通过。1035×1809 下 WebView2 CapturePreview JPEG 本身约 35ms/帧，页面帧率上限约 25 fps，因此本次体感提升主要来自光标/输入延迟；游戏内实测待确认。
# GTA6 RealWeb v0.0.3 — HD Display Pipeline（1035×1809）

## 本包状态（P2.6 阶段记录）
这是源码 + 成品交付包。Host 二进制已在 Windows 上重新编译，`dist/dazacode.phone-kit/` 中附带与源码一致的 `phone-kit.asi`、`PhoneKitNativeInput.asi` 和 HD 版 `phone-kit-host.exe`；Luau 运行时已同步为 1035×1809。Host 的 1035×1809 截图、手机/桌面模式坐标点击与外部网页点击已通过本地探针验证；【P2.6 历史阶段记录】游戏内仍需按下方清单做一次实机确认（v0.0.3 已在 VODKA Continued 实机部署并持续迭代，最新验收状态以发布说明为准）。

## 本次分辨率改动
- 游戏手机 Render Target：1035×1809
- WebView2 CapturePreview 输出：1035×1809（由 Controller Bounds + `RasterizationScale = 3.0` 驱动，并检查 JPEG 实际尺寸）
- CSS Viewport：345×603（保持原有网页布局尺寸）
- Device Scale Factor：3.0
- WebView2 RasterizationScale：3.0；Zoom Factor：1.0
  - 注意：`CapturePreview` 抓的是 Controller 物理像素，若用 `ZoomFactor = 3.0` 会把截图缩回 345×603 导致所有帧被尺寸校验丢弃；因此密度由 RasterizationScale 提供，Zoom 保持 1.0。
  - Zoom = 1.0 时 CDP 鼠标坐标与 CSS 像素 1:1，手机/桌面模式均不需要再除以 DPR。
- 截图节奏：沿用 30 fps（P2.6 阶段 CapturePreview 记录；v0.0.3 当前为 screencast + 游戏 tick 同步）
- JPEG 编码：继续使用 WebView2 CapturePreview JPEG；其质量参数不由当前 API 显式控制

## 统一配置
- `display.toml` 是显示参数的唯一配置源。
- `tools/sync_display_config.py` 将配置生成到 `host/src/display.rs`，并同步 `mod/dazacode.phone-kit/scripts/phone_kit_runtime.luau` 的 Render Target 尺寸。
- `BUILD_P2_6.ps1` 会在编译前自动执行同步脚本。
- `dist/dazacode.phone-kit/display.toml` 和 Luau 运行时会在编译结束时更新。

## 涉及模块
- `host/src/main.rs`：Host 隐藏窗口、WebView2 Controller Bounds、RasterizationScale、CDP 设备模拟参数、截图节奏。
- `host/src/display.rs`：从 `display.toml` 生成的尺寸常量。
- `host/src/coords.rs`：CSS 到 CDP 坐标换算（Zoom=1.0 下 1:1）及回归测试。
- `host/src/capture.rs`：JPEG 尺寸头解析。
- `host/src/main.rs`：拒绝与目标尺寸不符的截图帧，避免错误尺寸进入 VISE。
- `mod/dazacode.phone-kit/scripts/phone_kit_runtime.luau`：Render Target 分配和绘制尺寸。

## Windows 编译
在源码根目录运行 PowerShell：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\BUILD_P2_6.ps1 -ViceHookModsPath 'E:\vodka-continued-win64\mods'
```

脚本会：
1. 从 `display.toml` 同步 Rust 和 Luau 尺寸；
2. 编译 `phone-kit.asi`；
3. 编译 Rust WebView2 Host；
4. 编译 `PhoneKitNativeInput.asi`；
5. 更新 `dist/`，并将原生输入 ASI 部署到 ViceHook 的 `mods` 目录。

## 已验证内容（本地探针，P2.6 阶段历史记录）
- 【历史阶段】当时 `cargo test` 17 项全部通过；当前 v0.0.3 源码包含 23 项单元测试，测试通过情况以 Windows 构建日志为准（发布说明中记录为 23 项全部通过）。
- 手机模式：`345x603 CSS, DPR 3, 1035x1809 output`，CapturePreview 帧实测 1035×1809，无 `capture dimension mismatch`。
- 手机/桌面模式原生鼠标点击均 1:1 命中（`CDP mousedown @170,247` → `press reached the page via CDP`）。
- 外部网页（bilibili.com）导航后帧仍为 1035×1809，点击与页面坐标一致。
- 重复按压去抖仍生效（同位置 +49ms 的第二次按压被 Host 抑制）。

## 首次实机验收（P2.6 阶段历史清单，不是 v0.0.3 当前待办）
1. 确认 `phone-kit_host.log` 中出现 `345x603 CSS, DPR 3, 1035x1809 output`。
2. 确认没有 `capture dimension mismatch` 日志。
3. 检查游戏手机文字、图标是否比 690×1206 版本清晰。
4. 测试鼠标悬停、点击、滚动和输入，确认坐标无偏移。
5. 连续运行至少 10 分钟，观察帧更新、黑屏、纹理丢失、CPU 和显存占用。

## 未验证事项（P2.6 阶段历史记录）
- 【历史阶段】当时尚未在 GTA VI + Vodka Continued + VISE 实机验证 1035×1809 的纹理分配、VISE 绘制尺寸、性能开销和长时间稳定性；v0.0.3 已完成实机部署和多轮实机反馈修复，最新验收状态以发布说明为准。
- 若游戏内出现尺寸不匹配，Host 会丢弃该帧并写入明确日志，不会把错误尺寸送入 VISE。


## 2026-12-29 延迟与灵敏度更新
- 已部署到游戏目录与 dist：主页 `index.html`（新提示 + `v0.0.3`）、`PhoneKitNativeInput.asi`（横纵等速 + 2ms 轮询）、`phone-kit-host.exe`（异步鼠标移动 + screencast 立即 ack / 取最新帧）。
- 游戏运行中替换时采用改名旧文件方式，需完全退出并重新启动游戏后新版 ASI/Host 才生效；旧文件保留为 `*.old-latency`。


## v0.0.4 RC1 — Native Input / Navigation 修订
- 输入屏蔽读取 `native-input/PhoneKitNativeInput.ini`：可关闭全局屏蔽、配置插件白名单、选择是否要求完整屏蔽成功；严格模式下任一目标插件无法建立临时输入所有权时，拒绝进入原生接管。默认屏蔽 Windows 窗口切换快捷键，保留截图/媒体键。
- 原生 ASI 的工作线程改为由脚本生命周期管理并在退出时 join；注册 ViceHook unload handler 请求有序停机；DllMain detach 不再执行输入所有权释放、互斥锁或管道写入等复杂逻辑。
- Host 普通模式 R 请求去重窗口从 800ms 缩短为 180ms（新增 3 项单元测试）；原生模式 R 仍作为网页键盘输入；普通模式 R 为“外部网站→RealWeb 主页→手机桌面”；原生模式 ESC 为浏览器后退（GoBack），主页按 ESC 不误退到上一外部网站。
- 源码完整性：恢复 5 个 ViceHook SDK 文件和 7 个 `.github` 工作流/模板文件；`native-input/CMakeLists.txt` 所引用的 SDK 路径在 ZIP 内实际存在。
- 快速访问：修复中文目录、生成脚本和快捷方式文件名；`生成快速访问.py` 只更新 `mod/` 与 `dist/` 内的 `index.html`，不再修改硬编码的游戏目录路径。
- 构建修复：`BUILD_P2_6.ps1` 使用 UTF-8 BOM，兼容 Windows PowerShell 5.1；构建前重新生成 6 个主页入口，运行 `cargo test --locked`，构建成功后同步 `PhoneKitNativeInput.ini` 到发行目录和 ViceHook mods 根目录，并更新 `dist/BUILD_STATUS_CN.txt`。
- 文档清理：主页版本徽标更新为 `v0.0.4`；安装说明包名、README 的采集描述、CHANGELOG 的旧 ACK/单测说明和 `NOTICE.md` 版本信息已同步。
- 本修订仍为 RC1 候选：Windows 编译结果以 `dist/BUILD_STATUS_CN.txt` 和构建日志为准，GTA VI 实机回归见 `TEST_CHECKLIST_CN.md`。