## RC4.4（帧节奏与响应优化 + 主页说明精简，基于 RC4.3；Host 已重新编译）
- 诊断依据（本机 18:43–18:56 实机日志）：动态页面期间每个新帧都在游戏线程解码 1035×1809 JPEG（RGBA 7,489,260 字节，vise.log 单局 3559 次 `picture_load`），`perf hitch: severe` 52 次、`top vise-luau` 单帧 17–65 ms；launcher.log 显示真实帧间隔中位数 46 ms、95 分位 66 ms（30 fps 预算 33.3 ms），30 fps 目标掉到约 20 fps。游戏端 DLSS 插帧 2x 在此间隔上生成过渡帧，把相邻两帧的页面内容混在一起 → 动态页强拖影；刷新率与输入延迟同时变差。
- `host/src/main.rs`（重新编译）：
  - `deliver_pending_screencast()`：截屏新帧到达即写盘并下发，不再等下一次游戏 tick；Luau 仍保持每 tick 只解码最新一帧，因此平均少等约一个 tick 的显示延迟。
  - 鼠标 CDP 串行分发：某条 `Input.dispatchMouseEvent` 120 ms 内没等到完成回调就继续发下一条（最多连续 3 次；用代次编号丢弃迟到的旧回调），重页面下点击/松键不再被慢的 mouseMoved 卡住（上一局日志出现过 1759 ms 才送到 CDP 的积压）。
  - 键盘 `Input.dispatchKeyEvent` 改为非阻塞发送，不再泵消息阻塞宿主。
- `phone_kit_runtime.luau`：新增帧预算保护——相邻 render tick 间隔 > 38 ms 且上一 tick 刚解码过时，本 tick 暂不解码（保留最新待解码帧，下一 tick 再解），最多隔一 tick 解码一次；tick 间隔恢复后自动回到每 tick 解码。
- `index.html`：主页底部说明删除“鼠标大小可在顶部选 2X（默认）或 1X（一半）”；2X/1X 按钮、localStorage 持久化与 `cursor_size` 事件不变。
- 拖影归因：RealWeb 每帧用不透明整屏精灵覆盖手机 Render Target（日志确认解码首像素 alpha=FF，无叠加混合），拖影来自游戏端 DLSS 插帧对“世界内动态屏幕”的插值；RC4.4 通过恢复游戏帧节奏使相邻帧位移与间隔变小，拖影应明显减轻。若仍明显，可临时将启动器“插帧”切 Off 做 A/B 对照确认。
- 待 GTA VI 实机确认：动态页面帧率/拖影、点击与打字延迟、主页底部说明、2X/1X 切换。

## RC4.3（脚本与主页调整，基于 RC4.2；Host/ASI 二进制与 RC4.2 相同）
- RealWeb 主页移除「桌面模式」按钮（网页固定为手机模式），右上角改为「鼠标大小：2X / 1X」两个可选项；2X 为 RC4.2 默认指针大小，1X 为缩至一半。
- 鼠标大小选择写入本机 `localStorage`（键 `realweb.cursorSize`），页面加载与点击时通过现有 `emit` 通道（`name:"cursor_size"`）通知 Luau 运行时，无需重新编译 Host。
- `phone_kit_runtime.luau`：新增 `cursor_scale`（默认 2）；`draw_native_cursor()` 高度 = `CURSOR_HEIGHT × (1X 时 0.5)`，宽度按 86:128 同比缩放；收到 `cursor_size` 事件后即时切换。
- 主页底部说明文字同步更新（网页固定为手机模式；鼠标大小可选 2X/1X）。
- 本调整为脚本/页面层改动，未改动 `phone-kit-host.exe`、`phone-kit.asi`、`PhoneKitNativeInput.asi`；离线渲染与 Host 探针已验证点击切换、事件下发与持久化，待 GTA VI 实机确认指针大小切换效果。

## RC4.2（源码候选，基于 RC4.1）
- 修正游戏侧光标坐标：`draw_native_cursor()` 改用 `ui_kit_draw` 的 UI 单位（`D.width()`×`D.height()`，1080 高）而不是 Render Target 像素 1035×1809；光标尖端不再偏离 CDP 命中位置（此前玩家照着光标点击，真实点击落在别处，表现为左键无反应）。
- 光标改为预渲染透明 PNG `scripts/phone_kit/cursor.png`（白色填充、黑色描边、经典箭头带尾、尖端在左上角热点），窗口高度 62 UI 单位（≈34.6 CSS px）；缺图时退化为内置 26 行跨距表绘制同一轮廓。
- Host 页面适配器的点击兜底改为“每个可信 CDP mousedown 只认领一次按键”的计数匹配，去掉时间窗判断，避免双击/视频播放立刻暂停。
- 回退失败的 RC4.2（ClickPipelineCursorFix）对鼠标调度器的 `page_sent`/`Work::Idle` 改动，恢复 RC4.1 已验证的 CDP 串行分发链路。
- 本候选已完成 Windows 编译与本地 Host 探针点击验证，待 GTA VI 实机确认。

## RC4.1（源码候选）
- 修正 CDP mouseMoved 在按钮边沿前错误使用新按钮状态的问题，移动事件现在使用边沿前状态，随后再发送按下/抬起。
- 将游戏侧独立光标改为黑描边白填充的箭头形状，并对 Render Target 边缘进行裁切。
- 本候选尚未完成 Windows 编译和 GTA VI 实机验证。

## GTA6 RealWeb v0.0.4 RC4 — Native Cursor independent render (experimental)

- 移除注入网页的 DOM 光标绘制；页面适配器只保留 CSS 坐标用于输入/点击 fallback。
- Host 在收到 ASI `native_mouse` 时立即更新最新光标快照，和 CDP 串行输入队列解耦。
- Host 每次收到游戏侧 `tick` 只向 Luau 发送一份最新快照，避免把 ASI 高频采样全部堆入 VISE 事件队列。
- Luau 在手机 Render Target 绘制网页帧后叠加独立光标，显示不再等待 CDP 命令完成或 WebView2 下一张截图。
- 预期仍有至多一个游戏帧的事件交接延迟；网页 hover/点击命中仍由 CDP/WebView2 驱动。
- **实验源码候选**：未运行 Windows 编译、Rust 测试或 GTA VI 实机回归；`dist` 中 EXE/ASI 仍为 RC3 旧产物，必须先重编，禁止直接安装现有二进制。

> Historical changelog: some early v0.0.3 entries below record stage-specific measurements and flow-control notes that were later superseded. See PACKAGE_NOTE_CN.md and the v0.0.4 RC4 section below for current experimental candidate behavior.

## GTA6 RealWeb v0.0.4 RC2 — serialized mouse input and cursor synchronization (2026-12-29)

- Replaced fire-and-forget per-sample CDP mouse movement with a serialized dispatcher: at most one mouse CDP command is in flight.
- Consecutive pending move-only samples are coalesced to the newest coordinate, preventing stale pointer positions from accumulating while WebView2 is busy.
- Mouse press/release and wheel actions remain FIFO and are never dropped or coalesced across.
- [RC2 historical behavior] The in-page cursor message was posted only after the corresponding CDP mouse action batch completed. RC4 removes that DOM cursor and uses a separate game-side overlay.
- Added three queue behavior tests and a warning log when a mouse sample waits at least 25 ms before CDP dispatch.
- Build script now marks BUILD IN PROGRESS / BUILD FAILED and deploys NativeInput to the live ViceHook directory only after all build/staging steps succeed.
- Source-only candidate: Windows compilation and GTA VI in-game validation are pending.

## GTA6 RealWeb v0.0.3 — CDP screencast capture at 1035x1809 (Host 0.3.1, 2026-12-29)

- Replaced the per-frame synchronous `CapturePreview` loop in normal in-game mode with WebView2 CDP `Page.startScreencast` + `Page.screencastFrame` event receiver (`GetDevToolsProtocolEventReceiver`), JPEG quality 80, maxWidth/maxHeight 1035×1809 (resolution unchanged). `--render` previews still use `CapturePreview`.
- Flow control (corrected to match the current implementation): on each screencast frame the Host immediately sends `Page.screencastFrameAck` (not gated on game tick), stores only the newest pending frame for the game tick to consume, and drops older frames. If no valid frame arrives within 1.8s, or after a valid frame a wrong-size streak lasts 1.8s, the Host automatically falls back to `CapturePreview`.
- CDP calls from screencast event callbacks use a new fire-and-forget path (`cdp_call_async`) so they do not pump messages inside a WebView2 event handler; synchronous `cdp_call` there caused the ack to deadlock.
- Probe results at 1035×1809: continuous pointer-move benchmark 21.3 fps → 34.0 fps (move-limited ~30Hz input); 150 page-changing moves at 8ms produced 150 frames = 64.2 fps; with per-frame `tick` sync 150 ticks produced 136 frames = 57.9 fps (PowerShell send pace ~64Hz). Probe click chain still passes; 18 Host unit tests passed at that stage (current suite: 26 tests). In-game decode/VISE behavior still needs user verification.

## GTA6 RealWeb v0.0.3 — game-tick frame sync (Host 0.3.1 + Luau, 2026-12-29)

- Luau runtime sends one `{"t":"tick"}` request at the end of every rendered phone frame. Host switches to tick-paced capture after the first request: at most one capture per game tick, coalescing extra ticks while a capture is in flight, and stops capturing when the phone is not being drawn (paused/closing/off-screen). Before the first tick (probes or startup) Host keeps the legacy time-paced capture.
- Host stdin now wakes the UI thread immediately as well (previously only the native pipe and capture completion did), cutting command latency from Luau/plugin input.
- Verified with a local Host probe: 40 ticks at 50 ms produced one frame per tick (40 frames), and frame count stayed unchanged during idle periods without ticks. Manual in-game check pending.

## GTA6 RealWeb v0.0.3 — ESC crash fix + frame decode pacing (Host 0.3.1 + ASI + plugin, 2026-12-29)

- Ordinary-mode ESC while RealWeb is open is now intercepted in the native ASI keyboard hook and blocked from GTA (`blockGameKey(VK_ESCAPE)`) and routed to `return_home`, closing RealWeb back to the phone home screen. This prevents ESC from opening GTA's pause menu while a RealWeb page is drawn on the handset screen (the state that preceded the `larp-image+0x4D9F055` 0xC0000005 crashes).
- Native takeover mode keeps the existing behavior for ESC: the game's keyboard input is blocked and the key is forwarded to the page as `Escape`.
- VISE C plugin `on_key` also routes ordinary-mode ESC to `return_home` as a fallback.
- Luau runtime now queues only the newest incoming frame and calls `picture_load` at most once per render tick instead of decoding every queued JPEG; this drops frames the game cannot draw and avoids redundant 7.5 MB RGBA decodes when Host capture outruns the game tick.
- Host dedupe hash switched from SipHash `DefaultHasher` to FNV-1a over the JPEG on the UI thread, cutting per-frame UI-thread hashing cost.
- Built on Windows: 17 Host unit tests pass; probe produces 1035×1809 frames and click hit-tests pass; in-game ESC/RealWeb verification pending.

## GTA6 RealWeb v0.0.3 — input responsiveness pass (Host 0.3.1 + ASI, 2026-12-29)

- Native input ASI now samples `getMouseState` on its own 4 ms thread (~250 Hz) while native takeover is active, instead of once per game frame (`WAIT(0)`, ~22 Hz at the game's frame rate); keyboard hooks were already event-driven.
- Host input pipe poll shortened from 8 ms to 2 ms (both Host and ASI sides); pipe input now wakes the Host UI thread immediately via `PostMessage` instead of waiting for the 16 ms WM_TIMER tick.
- Host UI loop uses 1 ms timer resolution and a 4 ms tick; the next CapturePreview is scheduled immediately when the previous capture completes instead of waiting for timer quantization.
- Pointer move bursts are coalesced per Host batch to the latest position while preserving every button press/release edge; the in-page cursor message is posted before the synchronous CDP call; routine `native_mouse` command logging was removed from `phone_kit_host.log`.
- Host-only benchmark (continuous pointer moves): emitted frames rose from ~18.7 fps to ~21.9 fps (≈+17%); 17 unit tests and mobile/desktop/external-page click probes pass. Note: WebView2 `CapturePreview` JPEG at 1035×1809 itself takes ~35 ms, so page-frame cadence remains capped near 25 fps; the largest gain is in cursor/input latency. In-game validation pending.
## GTA6 RealWeb v0.0.3 — HD display pipeline (Host 0.3.1, 2026-12-29)

- Raise the handset Render Target and WebView2 capture output to 1035 x 1809 while preserving the 345 x 603 CSS viewport.
- Set mobile deviceScaleFactor to 3.0 and drive output density with WebView2 `RasterizationScale = 3.0` at `ZoomFactor = 1.0`; CapturePreview captures controller physical pixels, so zoom-based density shrank frames to 345x603 and made the dimension check discard every frame.
- Add `display.toml` as the canonical display configuration and a sync script that generates Rust constants and updates the Luau Render Target dimensions.
- Keep native mouse CSS-to-CDP coordinates 1:1 (ZoomFactor 1.0); both mobile and desktop clicks hit the page at the cursor position.
- Inspect JPEG SOF headers and discard frames whose encoded dimensions do not match the configured Render Target.
- Keep the capture cadence at 30 fps; JPEG encoding quality remains controlled by WebView2 CapturePreview.
- Verified on Windows: 17 unit tests pass, probes produce 1035x1809 frames with no dimension mismatch, and mobile/desktop/external-page mouse clicks reach the page in place; in-game VISE validation still pending.

# P2.6.1 - Native-only browser input

- Removed legacy D-pad virtual cursor and simulated Enter/A/B/scroll controls from the remote-page adapter and Luau runtime.
- Native ASI mouse/keyboard messages are now the only remote-page input path.
- Cursor is hidden outside native takeover mode.

## P2.6 — Native input bridge (development)
- Added ViceHook native input ASI, duplex named-pipe transport, Host input receiver, WebView2 event adapter, and Luau mode gating.
- Windows build and in-game validation are still pending.

# Changelog

## P2.5.5 - Mobile website rendering

- Default external browsing mode now emulates an Android phone in WebView2: Android User-Agent derived from the installed Edge Chromium version, 345x603 CSS viewport, DPR 2, and touch emulation.
- Added a launcher toggle for Phone mode / Desktop mode. Desktop mode restores the original WebView2 User-Agent and clears mobile viewport/touch emulation.
- The GTA phone render target remains 690x1206; this change affects the website's reported device environment, not the game texture dimensions.

# Changelog

## 0.3.0 (2026-12-14)

- New example: **VI Menu on the phone** (`dazacode.phone-vi-menu`). Every page, toggle, value and
  spawner of the [VI Menu](https://github.com/dazacode/vi-menu) mod menu (0.3.0 or newer), drawn with
  shadcn-vi and driven like a mod menu.
- Apps can use other mods' files: `files` in `app.json` names them, and `file.read`, `file.append` and
  `file.write` reach only those, inside the game folder.
- `phone.raw = true` lets a page move its own cursor; the keyboard then arrives as pad buttons too.
- A held d-pad button repeats (after 0.35 s, every 0.07 s), and `phone.on('pad', (b, repeat) => ...)`
  says which presses are repeats.

## 0.2.1 (2026-12-14)

- Fix: built-in game calls (`money.get`, `money.move`, `clock`, `notify`) failed in game, so the Wallet
  showed no balances. They called game natives from an event handler, outside VISE's script tick. They
  now run on the next tick, and a failure is logged to `vise.log`.
- README, website and preview card show the Wallet in game.

## 0.2.0 (2026-12-14)

- shadcn-vi for phone apps (optional, recommended): the shadcn/ui design system from
  [shadcn-vi](https://github.com/dazacode/shadcn-vi) as `sdk/shadcn-vi/`. It has shadcn-vi's 11 themes
  in dark and light, its 70 Lucide icons, and about 30 components built for the controller: buttons,
  badges, cards, alerts, items, inputs, switches, checkboxes, sliders, tabs, toggles, accordions,
  tables, dialogs, drawers and Sonner toasts. Themes and icons are generated from shadcn-vi, and CI
  keeps them in step. See docs/SHADCN-VI.md.
- The Wallet example is rebuilt with shadcn-vi: total balance, deposit and withdraw tabs, three
  amounts, recent transfers and toasts.
- Controller: A flips checkboxes and switches, opens accordion rows and steps through selects. Left and
  right change sliders and selects. An open dialog keeps focus inside it, and B closes it.
- The base style no longer treats checkboxes, radios and sliders as text fields, and gives way to any
  component style.
- Host: `--demo` answers built-in calls with sample data, and `--pad` presses buttons in order, for
  previews without the game. Previews use their own browser profile.

## 0.1.0 (2026-12-14)

First release.

- Apps get a tile on the iFruit home screen and draw on the handset's own screen while open.
- Page SDK: `phone.call`, `phone.on`, `phone.emit`, `phone.close`, `phone.log`, d-pad focus navigation,
  keyboard typing and a base style.
- Built-in game calls: `money.get`, `money.move`, `clock`, `notify`, `phone.version`. Other calls go to
  Luau scripts as `phone_kit.call` events.
- The web host starts with the first app, sends frames only when the page changes, and ends with the game.
- Closing an app waits for the game to stop drawing the app's screen before freeing it. This fixes a
  crash seen in testing right after closing an app.
- Example app: Wallet (cash and bank balances, deposit and withdraw).
\n\n## P2.6.7\n原生键鼠输入改为 Host 端 WebView2/CDP 输入分发，并加入 345×603 CSS 视口坐标换算；仍待 Windows 编译和实机校准。\n\n\n## P2.6.8\n加入 ASI/Host/Luau 输入状态诊断，并为普通模式 R 增加 ASI 备用返回路径；仍待编译和实机验证。\n

## P2.6.9
ASI 增加不依赖命名管道的本地诊断日志，Host 增加管道连接与 ARM 发送日志。仅用于定位链路，不代表输入功能已修复。


## 2026-12-29 主页提示/版本号、指针灵敏度与延迟优化
- RealWeb 主页提示改为「↓方向键可调出键鼠操作，再次按↓则退出键鼠操作，退出后R键返回手机桌面」，页头加入版本号 `v0.0.3`。
- ASI `PhoneKitNativeInput.asi`：修正鼠标横纵灵敏度不一致（按游戏窗口宽高与手机页面 345×603 的纵横比补偿 Y 轴增益，使相同物理位移对应相同 CSS 像素位移）；鼠标采样间隔 4ms→2ms。
- Host `phone-kit-host.exe`：普通鼠标移动与滚轮改用异步 CDP 调用，不再阻塞 UI 线程；screencast 收到帧立即 ack 并只保留最新帧，由游戏 tick 取最新帧，减少一帧级输入延迟；页面光标改用 `translate3d` 并去掉 `drop-shadow` 滤镜。
- 探针：`bench-input.ps1` 120 次移动 8ms 间隔产出 86 帧（43.1 fps）；`probe-host.ps1` 点击经 CDP 命中；`cargo test` 通过。


## GTA6 RealWeb v0.0.4 — Native Input / Navigation candidate (2026-12-29)

- Added configurable ViceHook keyboard-handler shielding via `PhoneKitNativeInput.ini`: global shield enable/disable, exact plugin filename exclusions, and strict mode that refuses takeover if complete shielding cannot be established.
- Split Windows task-switching shortcut blocking from PrintScreen/media/browser-key blocking. Screenshot/media keys are allowed by default.
- Reworked NativeInput worker lifecycle: workers are owned and joined by the script thread; a ViceHook unload handler requests shutdown; DllMain detach no longer releases input owners or writes to the pipe under Loader Lock.
- Reduced duplicate ordinary-mode R request debounce from 800 ms to 180 ms and added three debounce unit tests.
- Clarified controls: ordinary-mode R returns external pages to RealWeb home, then exits to the phone desktop; native-mode R remains a webpage key; native-mode ESC invokes WebView2 browser Back (`GoBack`) rather than sending Escape to the page.
- RC1 source candidate. Run `BUILD_P2_6.ps1` on Windows; only when `dist/BUILD_STATUS_CN.txt` reports `Windows build completed` are the EXE/ASI files in `dist/` valid v0.0.4 build outputs. In-game regression remains to be completed per `TEST_CHECKLIST_CN.md`.
