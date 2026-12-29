# P2.6 原生键鼠接管开发进度

## 已写入源码
- 新增 `native-input/` 独立 ViceHook x64 ASI 工程，复用 P2.4 附带的 ViceHook SDK 头文件与导入库。
- ASI 创建 `\\.\pipe\PhoneKitNativeInput` 双向命名管道；Host 可用 `ARM 1/ARM 0` 启停。
- ASI 在原生键盘回调中识别 ↓ 按下沿，使用 `inputOwnerPush` 接管键盘、鼠标按钮与指针；退出用 `inputOwnerPop` 释放。
- 每帧读取 `getMouseState`，向 Host 发送归一化鼠标坐标、按钮和滚轮；键盘发送 VK、扫描码、修饰键、按下/抬起及字符文本。
- Rust Host 新增命名管道客户端，将原生输入事件送入 WebView2；网页 adapter 新增原生鼠标/键盘事件处理。
- Luau 接收 native_mode 状态，在接管时暂停 R、方向键、A/B 等旧控制；↓ 从旧 DPAD 映射移除，避免冲突。
- 新增 `BUILD_P2_6.ps1` 统一构建 VISE 插件、Rust Host 和原生 ASI。

## 当前限制 / 未验证项
- 尚未在 Windows/MSVC 下编译，Rust Windows Host 也尚未执行 `cargo build`。
- 尚未在 GTA VI + Vodka/ViceHook + VISE 环境实测命名管道连接、游戏输入屏蔽、鼠标坐标映射和网页事件。
- WebView2 页面收到的是合成 DOM Pointer/Mouse/KeyboardEvent，不是系统级 trusted input；对依赖 `isTrusted` 的网页控件可能有限制。
- 鼠标坐标当前按 ViceHook 游戏窗口归一化坐标映射到 WebView2 viewport；手机实际屏幕在游戏窗口中的矩形映射仍需实机校准。
- `keyToText` 与键盘修饰键行为需实机确认，IME/复杂输入法组合输入暂不保证。
- 必须将 `PhoneKitNativeInput.asi` 与原有 `phone-kit.asi` 一同安装在 ViceHook 可加载的插件目录。

## 构建
在 Windows x64、VS2022 C++ 工具链、Rust stable 环境运行：
`powershell -ExecutionPolicy Bypass -File .\BUILD_P2_6.ps1`


## P2.6.5 部署路径修正
- `PhoneKitNativeInput.asi` 属于 ViceHook 原生 ASI，不是 VISE 插件。构建脚本此前只复制到 `dist\\dazacode.phone-kit\\plugins`，这个目录本身不保证会被 ViceHook 的原生 ASI 加载器扫描。
- 新构建脚本增加 `-ViceHookModsPath` 参数，默认 `E:\\vodka-continued-win64\\mods`，构建后复制到 ViceHook mods 目录；若路径不存在则明确报错，不再静默产出一个缺少原生模块的部署包。
