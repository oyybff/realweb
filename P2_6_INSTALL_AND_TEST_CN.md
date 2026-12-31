# P2.6 原生键鼠接管候选源码包

> **历史记录，仅供开发过程参考，不代表 v0.0.4 当前状态。**
> 本文是 P2.6 阶段的安装与测试记录。v0.0.3 已在 Windows/MSVC 上完成编译，并在 VODKA Continued 环境实机部署与持续迭代；当前安装路径、目录术语、验收结果和已知问题请以发行包内的 README_安装说明.txt 与发布说明为准。本文后续“尚未编译/未实机验证”等表述仅反映 P2.6 当时状态。

## 本版目标
在 P2.5.5 WebView2 手机网页渲染基础上，增加 ViceHook 原生输入 ASI，通过双向命名管道把 PC 鼠标/键盘输入送到 WebView2。

## 编译
在 Windows 11 x64、VS2022 C++ 工具链、CMake 和 Rust stable 环境，从工程根目录执行：

```powershell
powershell -ExecutionPolicy Bypass -File .\BUILD_P2_6.ps1
```

脚本会依次构建：
1. `phone-kit.asi`（VISE 插件）
2. `PhoneKit\phone-kit-host.exe`（Rust/WebView2 Host）
3. `PhoneKitNativeInput.asi`（ViceHook 原生输入模块）

产物会放入 `dist\dazacode.phone-kit\plugins`。

## 安装
将 `dist\dazacode.phone-kit` 按原有 VISE mod 方式部署；另外将 `PhoneKitNativeInput.asi` 放入 ViceHook 自己加载原生 ASI 的 mods 目录（默认 `E:\vodka-continued-win64\mods`）；它不是 VISE 插件，不能只放在 `dist\dazacode.phone-kit\plugins`。新版构建脚本会同时复制到该目录，也可用 `-ViceHookModsPath` 指定实际目录。不要删除原有 WebView2 Runtime、用户数据目录或 mod 文件。

## 预期操作
- RealWeb 打开后，默认保持旧的手机方向键/按钮控制。
- 按一次键盘 ↓：原生 ASI 进入键鼠接管，屏蔽 GTA 的键盘/鼠标输入。
- 接管时，PC 鼠标移动、左/右/中键、滚轮和键盘按键状态送入 WebView2。
- 再按一次 ↓：退出接管并释放 ViceHook input owner，恢复 Luau 原有 R、A/B、方向键逻辑。
- 关闭网页/手机时 Host 发送 ARM 0，ASI 强制退出接管。

## 建议验收顺序
1. 先确认 VISE 的 `phone-kit.asi` 已加载、ViceHook 的 `PhoneKitNativeInput.asi` 已加载，且 Host 已启动。若原生 ASI 未进入 ViceHook 的 mods 加载目录，按 ↓ 不会有任何反应。
2. 打开 RealWeb，不按 ↓：确认原来的方向键虚拟光标和 A/B 操作仍工作，GTA 鼠标视角正常。
3. 按 ↓：确认模式切换后 GTA 视角不再随鼠标转动。
4. 测试鼠标移动、左键、右键、中键、滚轮。
5. 测试输入框中的字母、数字、空格、退格、方向键、Enter、Ctrl/Shift/Alt 组合键。
6. 再按 ↓：确认鼠标不再送入网页、GTA 输入恢复、旧方向键/R/A/B 逻辑恢复。
7. 在接管状态关闭手机/切换其他 App：确认输入 owner 被释放，不残留键盘或鼠标按下状态。

## 重要限制
- 【历史阶段说明，不代表 v0.0.3】本源码包在 P2.6 当时尚未在 Windows/MSVC 编译，也未在 GTA VI 实机验证；当前版本状态见 README_安装说明.txt、REVISION_SUMMARY_CN.md 与发布说明。
- 网页收到的是合成 DOM Pointer/Mouse/KeyboardEvent，并非系统级 trusted input；依赖 `event.isTrusted` 的网页控件可能拒绝事件。
- 当前鼠标坐标把 ViceHook 游戏窗口归一化坐标映射到 WebView2 viewport；游戏内手机矩形区域的精确映射需要实机校准。
- IME/中文输入法组合输入尚未实现完整 composition 流程；基础字符、按键和常见修饰键已接入候选实现。
- 如 ViceHook SDK ABI 与实际运行版本不一致，原生 ASI 可能需要按本机 SDK 重新编译。
