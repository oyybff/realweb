# P2.6.2 Native Cursor Fix

## 修复原因
P2.6.1 的网页输入适配器排除了 `app.phone-kit` 内部域名。RealWeb 启动页使用该内部地址，因此适配器没有在启动页运行；即使 ASI 发来 `native_mode`，启动页也没有监听器显示原生光标。

## 修复
移除内部域名排除条件，让原生输入适配器在 WebView2 内部启动页和外部网页都运行。适配器仍只处理 `native_mode`、`native_mouse`、`native_key`，旧 D-pad/虚拟光标控制没有恢复。

## 验证边界
已检查源码条件、JavaScript 语法和 ZIP 完整性。未进行 Windows 编译、ASI 加载验证或 GTA VI 实机测试。若按 ↓ 仍无模式变化，下一步应查看 Host 日志和 ViceHook ASI 加载日志，确认 ASI 是否加载、管道是否连接、Host 是否发送 ARM 1，以及 ASI 是否回报 native_mode。
