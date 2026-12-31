# RC4.4 Frame Response & Hint Cleanup（帧节奏/响应优化 + 主页说明精简，基于 RC4.3）

## 需求
1. 消除按动态页面时的明显拖影（滚动、切换、视频等页面内容持续变化时）。
2. 提升网页响应速度（画面刷新与输入到画面的延迟）。
3. 删除 RealWeb 主页底部说明中“鼠标大小可在顶部选 2X（默认）或 1X（一半）”一句；2X/1X 功能不变。

## 实机诊断结论（18:43–18:56 本机日志）

| 证据 | 结果 |
| --- | --- |
| `vise.log` | 单局 3559 次 `game ui picture: loaded ... 1035x1809`，每次解码 RGBA 7,489,260 字节；`perf hitch: severe` 52 次，`top vise-luau` 17–65 ms。 |
| `launcher.log` | 浏览动态页期间真实呈现间隔：中位数 46 ms、95 分位 66 ms、最长 87 ms（30 fps 预算 33.3 ms），即 30 fps 掉到约 20 fps；`prep_ms` 10–21 ms。RealWeb 关闭后恢复 33.3 ms 稳定。 |
| `phone_kit_host.log` | 重页面点击时 `mouse dispatch backlog` 多次 500–1759 ms 才送到 CDP。 |
| 渲染路径核对 | `draw_page()` 用不透明整屏精灵覆盖 rt.id（`color_parts` alpha=1→255），解码首像素 `#101115FF` alpha=FF：不存在 RealWeb 侧帧叠加。 |

**根因**：
- 拖影：手机屏幕是 3D 场景内的 Render Target，游戏端 DLSS 插帧 2x 会在两帧真实画面间生成过渡帧；当每帧解码 1.87 MP JPEG 使游戏从 30 fps 掉到 ~20 fps 时，相邻真实帧间隔 40–87 ms，页面位移大且插帧光学流跟踪不准确，过渡帧把前后两帧页面叠在一起 → 肉眼可见的强拖影（用户截图即一帧中叠着旧滚动位置的新旧页面）。
- 响应慢：帧率下降 + 帧交付要多等一个 tick + 重页面时 CDP 鼠标串行队列被慢的 mouseMoved 阻塞。

## 修改内容

1. **`host/src/main.rs`**（Rust，重新编译 471,040 字节）
   - `deliver_pending_screencast()` 去掉 `tick_sync && !tick_pending` 门控：screencast 新帧到达即 `process_screencast_bytes()` 写盘并 `send({"t":"frame"...})`。Luau 事件里只保留最新 `pending_frame`、每 tick 最多解码一帧，因此突发不会增加解码次数，只把显示延迟平均减少约一个 tick（33 ms 级）。`tick_pending`/`tick_sync` 仍保留给 CapturePreview 回退路径按游戏 tick 节流。
   - 鼠标 CDP 分发增加代次编号与看门狗：`Host.mouse_inflight / mouse_inflight_since / mouse_inflight_timeouts`、`mouse_action_complete(gen)`、`mouse_dispatch_watchdog()`（每 4 ms `tick()` 调用）。单条命令 120 ms 未收到完成回调即继续发下一条，最多连续 3 次超时后等待一次回调；迟到的旧代次回调被忽略，不会二次推进队列。
   - `dispatch_native_key()` 改用 `cdp_call_async()`，避免重页面时同步等待泵消息卡住宿主线程（影响后续按键、点击与帧下发）。

2. **`mod/dazacode.phone-kit/scripts/phone_kit_runtime.luau`**
   - 新增帧预算保护：记录相邻 `render` tick 间隔 `tick_gap` 与上一 tick 是否解码；当 `tick_gap > 38 ms` 且上一 tick 刚解码过时，本 tick 跳过解码并保留 `pending_frame`（新帧会覆盖为最新），下一 tick 再解码；间隔恢复（≤38 ms）或上一 tick 未解码时照常每 tick 解码。进入限流时写一条 `frame budget: ...` 日志（最多每 10 秒一条）。

3. **`mod/dazacode.phone-kit/scripts/phone_kit/apps/realweb/index.html`**
   - 底部说明：“↓方向键可调出键鼠操作：网页固定为手机模式；鼠标大小可在顶部选 2X（默认）或 1X（一半）。键鼠模式下…” → “↓方向键可调出键鼠操作：网页固定为手机模式。键鼠模式下…”。
   - 顶部 2X/1X 按钮、`realweb.cursorSize` 持久化、`cursor_size` emit 逻辑、状态提示文字均未改。

4. **同步/部署**
   - `dist/dazacode.phone-kit/scripts/phone_kit_runtime.luau`、`dist/.../index.html`、`dist/.../plugins/PhoneKit/phone-kit-host.exe` 已同步。
   - 游戏目录 `E:\vodka-continued-win64\scripts\phone_kit_runtime.luau`、`...\scripts\phone_kit\apps\realweb\index.html`、`...\plugins\PhoneKit\phone-kit-host.exe` 已更新；旧 host 备份为 `plugins\PhoneKit\phone-kit-host.exe.rc43-bak`。
   - `dist/BUILD_STATUS_CN.txt` 更新为 RC4.4。

## 验证（已完成，离线）
- `cargo build --release`：BUILD_EXIT=0（8.4 s，增量）；产物 471,040 字节，MD5 `3ACAB686154373ED311C9C9F7DE97E84`，dist 与游戏目录哈希一致。
- `phone-kit-host.exe --vise <测试目录> --render realweb --frames 8`：exit=0；渲染图确认顶部「网页模式 [手机模式]」「鼠标大小 [2X(选中)] [1X]」，底部说明已无 1X/2X 句，2X/1X 按钮与快速访问完整。
- Host 探针（真实 WebView2 + 原生鼠标注入）：加载 emit `cursor_size` 正常；点击 1X→emit v=1；点 2X→emit v=2；重开持久化为 2（已恢复默认 2X）；`CDP click @317,83 / @281,83 target=BUTTON` 命中正常（新代次分发逻辑无回归）。

## 待实机确认
- 动态页（抖音/滚动新闻）拖影是否明显减轻、游戏帧率是否回升（可在 F9 性能浮层看真实 FPS）。
- 点击/打字响应是否更跟手。
- 主页底部说明已删句；2X/1X 切换仍正常。
- 若拖影仍明显：临时把启动器设置里“帧生成/插帧”切 Off（或 2x→1x）对照一次——若拖影消失即可确认是游戏端 DLSS 插帧对世界内屏幕的插值，下一步只能从插帧或限制传帧分辨率（需另行确认画质取舍）入手。

## 回滚
- `plugins\PhoneKit\phone-kit-host.exe.rc43-bak` → `phone-kit-host.exe`。
- `scripts\phone_kit_runtime.luau`、`scripts\phone_kit\apps\realweb\index.html` 回退到 RC4.3（`%TEMP%\rc43_test\backup\*.rc42` 为 RC4.2 备份，RC4.3 版本见上一版 zip）。
