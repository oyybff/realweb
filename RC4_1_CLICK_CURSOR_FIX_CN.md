# RC4.1 Native Cursor / Click Fix（源码候选）

## 针对 RC4 实机反馈

- 原生鼠标移动延迟已经消失，保留 RC4 的 Host 最新坐标快照与 Luau 每帧叠加路径。
- 光标显示不符合预期：重画为黑色描边、白色填充的箭头指针，并在 Render Target 边缘裁切。
- 左键点击无反应：修正 CDP 事件顺序。鼠标移动事件必须携带按钮边沿发生前的 `prior` 状态，再发送 `mousePressed` / `mouseReleased`；不能在按下边沿前先用 `next` 状态报告按钮已按下。

## 修改文件

1. `host/src/main.rs`：`enqueue_mouse_plan()` 中 `mouseMoved.buttons` 从 `next` 改为 `prior`。
2. `mod/dazacode.phone-kit/scripts/phone_kit_runtime.luau`：替换原来横条形光标为箭头形光标，保留独立游戏侧绘制，不把光标重新放回网页截图。

## 保持不变

- ASI 2ms 鼠标采样与相对位移积分。
- Host 最新坐标快照与 tick 同步。
- CDP 串行队列、移动事件合并、按钮边沿 FIFO。
- 1035×1809 Render Target、345×603 CSS 视口、DPR 3。
- v0.0.3 已验证稳定基线不变。

## 验收重点

1. 光标应呈现白色箭头、黑色细描边，不应再像短黑条。
2. 光标尖端应指向实际点击位置。
3. 点击 RealWeb 首页的“打开网页”、Google、Bing；应只触发一次。
4. 在外部网页点击链接、输入框和视频播放按钮。
5. 按住左键拖动后松开，确认不会残留按键。
6. 快速连续点击，确认没有双击或误吞首击。
7. 退出原生模式后光标立即消失。

## 构建与验证状态

本包仅修改源码，未在当前环境进行 Windows/MSVC、Rust/Cargo 或 GTA VI 实机编译验证。`dist` 内的预编译 EXE/ASI 仍是旧构建，不能把它们当作本次修复结果直接安装。请在 Windows 按 `BUILD_P2_6.ps1` 完整重编 Host、PhoneKitNativeInput.asi 与 phone-kit.asi 后再部署。
