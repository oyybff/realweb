# P2.5.2 虚拟键盘与返回手机桌面
- 地址输入框按 A / Enter 打开屏幕键盘。
- 方向键选择字符，A / Enter 输入。包含字母、数字、网址符号、空格、退格、清空和前往。
- B 在键盘打开时关闭键盘。R 退出 RealWeb 并返回手机桌面。
- R 检测暂用 pcall(vise.input.key_just_pressed, "R")；若运行时未提供该 API，会安全忽略，需按实际 VISE 输入接口调整。
- 未进行 Windows 编译或 GTA VI 实机验证。
