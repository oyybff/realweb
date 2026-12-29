# P2.6.4 普通模式 R 返回修复

## 用户需求澄清
R 只要求在普通手机操作模式下返回手机桌面；原生键鼠接管模式不把 R 作为特殊返回键。

## 修改
- 移除 Native ASI 中专门拦截 R 并退出接管的逻辑。
- VISE 插件 `on_key` 在应用打开且收到普通模式 R 按下时，向 Host 发送 `return_home`。
- Rust Host 将 `return_home` 通过 stdout 回传给 VISE 插件。
- Luau 收到后仅在 `native_input_mode == false` 时调用既有 `close()`。
- 保留 Luau 原有每帧 R 检测作为备用路径。

## 检查范围
完成源码级插入断言与 ZIP 完整性检查。未执行 Windows/MSVC、Rust Windows 编译或 GTA VI 实机验证。请先在普通模式测试 R；原生模式下 R 不再有特殊返回行为。
