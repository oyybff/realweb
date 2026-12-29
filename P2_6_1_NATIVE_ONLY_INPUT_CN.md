# P2.6.1 原生键鼠优先版

## 本次调整
- 删除远程网页的 D-pad 虚拟光标移动、A/Enter 点击、B 返回、X/Y/PgUp/PgDn 滚动等旧控制分支。
- 删除 Luau Runtime 中对应的 PAD 光标控制与 Enter/LMB/RMB/PgUp/PgDn 模拟点击/滚动发送。
- 网页端只保留 native_mode / native_mouse / native_key 消息处理。
- 原生模式关闭时网页内指针隐藏；原生模式开启后才显示跟随 ASI 鼠标坐标的指针。
- 保留普通模式下 R 返回手机桌面的既有逻辑；原生模式下由 ASI 接管键盘，Luau 不处理 R。

## 重要边界
本包是针对用户反馈的源码调整版，不代表已经完成 Windows 编译或 GTA VI 实机验证。ASI 到 Host 的命名管道、Host 到 WebView2 的消息链仍需在目标环境验证。网页事件由 WebView2 页面脚本合成，`isTrusted` 不会为 true；这是当前隐藏 WebView2 渲染架构的限制。中文 IME、浏览器快捷键和部分需要可信系统输入的站点仍需专项验证。

## 部署提醒
`PhoneKitNativeInput.asi` 必须由 `native-input/BUILD_NATIVE_INPUT.ps1` 单独构建并放入 ViceHook 实际加载 ASI 的目录；`phone-kit.asi` 和 Host 仍按 VISE 插件结构部署。仅把两个文件都放进 VISE plugins 目录并不能保证 ViceHook 会加载原生 ASI。
