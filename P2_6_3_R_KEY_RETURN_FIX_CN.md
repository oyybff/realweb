# P2.6.3 R 键返回手机桌面修复

## 行为
- 普通手机控制模式：Luau 原有 R 检测仍然关闭 RealWeb 并恢复手机桌面。
- 原生键鼠接管模式：ASI 在原生键盘回调中优先识别 R，不把 R 发送给网页；ASI 先退出输入所有权，再通过命名管道发送 `native_return`。
- Rust Host 将 `native_return` 转发给 VISE 插件 stdout；Luau 收到事件后调用现有 `close()`，关闭浏览器并恢复手机桌面。
- ↓ 仍然只负责进入/退出原生键鼠接管，不改变其语义。

## 验证
已做源码插入断言、JavaScript 不受影响、ZIP 完整性检查。未进行 Windows/MSVC 编译或 GTA VI 实机验证。
