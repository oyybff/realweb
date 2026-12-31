# RC4.2 Native Cursor Anchor / Click Fix（源码候选，基于 RC4.1）

## 针对 RC4.1 实机反馈

1. 光标形状不正确、偏小、不清晰。
2. 左键点击网页按钮没有反应（滚轮正常）。

## 根因定位

- **光标坐标空间用错（同时导致“点不动”）**：`phone_kit_runtime.luau` 的 `draw_native_cursor()` 把 0..1 的归一化坐标乘上了 Render Target 像素值 `1035×1809`，再交给 `ui_kit_draw` 的 `D.rect/D.image`。而该绘制库的坐标系是 **1080 高的 UI 单位**（本机宽度 = 1080 × 1035/1809 ≈ 617.8），渲染时再整体放大 1.675 倍映射到 1035×1809。结果：屏幕上的光标实际位于归一化坐标 × 1.675 的位置（向右下偏移），靠近右侧/底部时还会被裁到屏幕边缘。玩家照着**屏幕上的光标**去点“抖音/Google”等按钮时，Host 通过 CDP 发出的真实点击落在**另一个位置**（例如面板空白处），页面因此毫无反应。
- **原光标是手写行表**：`CURSOR_ROWS` 只有 23 行、最大宽度 15，按 1.5 倍绘制，形状不是标准箭头（三角+楔形混合体），且在错误坐标空间里被拉伸，看起来又小又不清晰。
- **RC4.2 失败版（ClickPipelineCursorFix）的问题**：`advance_mouse_dispatch()` 在批次完成后把 `active_mouse_batch` 置空并返回 `Work::Idle`，没有清 `mouse_dispatching` 也没有继续出队，导致**整个鼠标 CDP 队列在第一批移动之后永久卡死**（Host 日志里只有 `native mouse mousePressed...` 却没有任何 `CDP mousedown`）。已完全回退该改动，鼠标调度恢复为 RC4.1 的已验证链路。

## 本次修改

1. **`mod/dazacode.phone-kit/scripts/phone_kit_runtime.luau`**
   - `draw_native_cursor()` 改用 `D.width()/D.height()`（UI 单位），`x = nx * D.width()`、`y = ny * D.height()`；光标尖端像素 = 归一化坐标位置，与 CDP 点击/网页命中测试完全重合。
   - 光标改为预渲染的透明 PNG 贴图 `scripts/phone_kit/cursor.png`（白色填充、黑色描边、经典箭头带尾，尖端位于图片左上角 (0,0) = 热点），每帧 1 次 `D.image` 绘制。
   - 尺寸：高 62 UI 单位（≈104 渲染像素 / ≈34.6 CSS 像素，约为 RC4.1 的 1.8 倍）；宽高比按图片 86:128。
   - 贴图加载失败时退回内置的 26 行跨距表（同一轮廓）绘制黑色剪影 + 白色内填，不会丢光标。
   - `render()` 在 `begin_frame` 之前预加载光标贴图。
2. **`host/src/main.rs`（仅注入页面的 `remote_keys` 适配器）**
   - 点击兜底改为“按次认领”计数：每个可信 CDP `mousedown` 只抵消一次按键（`realDowns > claimedDowns` 则认领并跳过 DOM 兜底），不再依赖时间窗，避免视频“播放又立刻暂停”的双击问题；180ms 内没有可信 mousedown 才在光标处兜底点击一次。
   - 鼠标 CDP 调度代码与 RC4.1 完全一致（未采用失败版的 `page_sent`/`Work::Idle` 改动）。
3. **新增资源 `mod/dazacode.phone-kit/scripts/phone_kit/cursor.png`**（172×256 RGBA，透明底；同时放入 `dist/dazacode.phone-kit/scripts/phone_kit/cursor.png`）。

## 验证

- 本机 Host 探针（新编译 exe）：`native_mouse` 在 CSS (172,246) 按下/抬起 → `CDP mousedown @172,246`、`CDP click @172,246 target=BUTTON#go`、页面 `#go` 处理器执行一次、`press reached the page via CDP`，无 fallback 重复点击。
- 连点两次地址栏：两次可信 click，两次认领，无 fallback。
- 坐标换算复核：光标尖端屏幕位置 = `nx·1035 / ny·1809` 渲染像素，与 `coords.rs` 的 `css = nx·345, ny·603`（DPR 3）一致。

## 待实机确认

- 进入原生键鼠模式后光标大小/形状/指向。
- 在 RealWeb 主页点“打开网页”“快速访问”按钮、输入框聚焦打字，在外部网页点链接/视频播放/暂停。