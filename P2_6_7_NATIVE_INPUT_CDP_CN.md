# P2.6.7 原生键鼠注入与坐标映射（开发阶段）

## 本版源码改动
1. Host 收到 ASI `native_mouse` 后，使用 Chromium DevTools `Input.dispatchMouseEvent` 分发真实浏览器输入，不再依赖页面构造 MouseEvent/PointerEvent 完成点击。
2. 鼠标坐标按 ASI 的 0..65535 归一化坐标映射到手机 CSS 视口 345×603（游戏渲染目标 690×1206、2 倍缩放）。
3. 左/右/中键状态变化分别发送 mousePressed/mouseReleased；滚轮通过 mouseWheel 分发。
4. Host 收到 `native_key` 后使用 `Input.dispatchKeyEvent` 分发按下/抬起、VK、修饰键和文本。
5. 页面内 JS 光标适配器仅负责显示光标，不再伪造网页鼠标/键盘/滚轮交互事件。

## 重要边界
- 坐标映射当前假定 ASI `getMouseState` 的 x/y 是整个游戏窗口 0..1 归一化坐标，且手机有效交互区域覆盖该坐标范围。若 SDK 实际坐标不是此语义，必须依据实机数据校准；本版尚未实现手机屏幕矩形自动识别。
- 键盘 CDP 映射覆盖常见控制键、字母、数字和部分功能键；OEM 标点键、IME、剪贴板、AltGr、复杂输入法组合仍需扩展与实测。
- 页面显示的光标仍由页面适配器绘制；实际点击/滚轮/键盘事件由 CDP 分发。
- 当前 CDP 调用使用同步等待方式，需在 Windows 环境验证输入延迟与 UI 消息泵行为。
- 尚未执行 Windows Rust 编译、MSVC 编译或 GTA VI 实机测试。不能将本版视为已验证可用。
