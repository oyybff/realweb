## GTA6 RealWeb v0.0.3 — CDP screencast capture at 1035x1809 (Host 0.3.1, 2026-12-29)

- Replaced the per-frame synchronous `CapturePreview` loop in normal in-game mode with WebView2 CDP `Page.startScreencast` + `Page.screencastFrame` event receiver (`GetDevToolsProtocolEventReceiver`), JPEG quality 80, maxWidth/maxHeight 1035×1809 (resolution unchanged). `--render` previews still use `CapturePreview`.
- Flow control is tied to the game: one unacknowledged frame is buffered; the Host sends `Page.screencastFrameAck` only when a game `tick` consumes it (or immediately in probe/no-tick mode), so Chromium paints/captures the next frame only when the game is ready and static pages produce no frames. If no frame arrives within 1.8s the Host automatically falls back to `CapturePreview`.
- CDP calls from screencast event callbacks use a new fire-and-forget path (`cdp_call_async`) so they do not pump messages inside a WebView2 event handler; synchronous `cdp_call` there caused the ack to deadlock.
- Probe results at 1035×1809: continuous pointer-move benchmark 21.3 fps → 34.0 fps (move-limited ~30Hz input); 150 page-changing moves at 8ms produced 150 frames = 64.2 fps; with per-frame `tick` sync 150 ticks produced 136 frames = 57.9 fps (PowerShell send pace ~64Hz). Probe click chain still passes; 18 Host unit tests pass (added base64 payload test). In-game decode/VISE behavior still needs user verification.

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
