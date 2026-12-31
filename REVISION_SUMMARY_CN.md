# RC4 Native Cursor Refactor（实验源码候选）

本轮重点：将网页 DOM 光标从 WebView2 截图中移除，改为 Host 最新鼠标快照 + Luau 手机 Render Target 独立绘制。CDP 输入命中链路保持独立。

**验证状态：** 已做源码静态修改与结构检查；未执行 Windows/MSVC 编译、Rust 测试或 GTA VI 实机测试。`dist` 预编译二进制仍为 RC3，不可视为 RC4 编译产物。详见 `RC4_NATIVE_CURSOR_REFACTOR_CN.md`。

---

# RealWeb v0.0.4 RC2 候选：鼠标同步与 Native Input / Navigation 修订摘要

> 本包在 RC1 Fixed 基础上追加鼠标输入调度修复。它是源码候选包；当前环境未执行 Windows 编译和 GTA VI 实机验证。

## 本次修改
- 恢复 ViceHook SDK（5 个文件）和 `.github` 工作流/模板（7 个文件），使源码包解压后即可独立构建。
- NativeInput 增加 `PhoneKitNativeInput.ini`：可启停 ViceHook ASI 输入屏蔽、按文件名配置白名单、选择严格完整屏蔽模式。
- Windows 系统窗口切换快捷键与截图/媒体快捷键分开控制；默认屏蔽 Win/Alt+Tab/Ctrl+Esc/Alt+F4/Alt+Space，默认保留 PrintScreen/媒体键。
- NativeInput 工作线程改为可控生命周期：不再 detach；注册 ViceHook unload handler 请求退出；脚本线程负责释放输入所有权并 join 工作线程；DllMain detach 不再执行复杂清理。
- Host 的普通模式 R 多来源去重窗口从 800ms 缩短至 180ms，并增加 3 项单元测试。
- 操作说明：普通模式 R 为“外部网页 → RealWeb 主页 → 手机桌面”；原生模式 R 是网页输入；原生模式 ESC 执行浏览器后退（GoBack）；在 RealWeb 主页按 ESC 不后退到上一外部网站。
- 修复快速访问目录/脚本/中文快捷方式文件名乱码；构建脚本在构建前重新生成 6 个主页入口。
- `生成快速访问.py` 只更新 `mod/` 与 `dist/` 内的 `index.html`，不再硬编码修改游戏目录。
- `BUILD_P2_6.ps1` 改为 UTF-8 BOM，兼容 Windows PowerShell 5.1；构建脚本运行 `cargo test --locked`，并将 INI 同步到发行目录和 ViceHook mods 根目录。
- 主页版本徽标更新为 `v0.0.4`；同步清理旧版本文档中的过时 CapturePreview/ACK/单测描述。
- 新增鼠标 CDP 串行调度：同一时刻只允许一个鼠标 CDP 命令在途；连续待处理的纯移动只保留最新坐标；按下/抬起/滚轮边沿严格保序。
- 网页虚拟光标改为在对应 CDP 输入批次完成后更新，避免显示光标先于 Chromium 实际命中测试位置。
- 增加鼠标队列单元测试 3 项，并在 Host 日志中记录超过 25ms 的鼠标调度积压。
- 构建脚本新增 BUILD IN PROGRESS / BUILD FAILED 状态；将 NativeInput ASI 部署推迟到所有构建与 dist 同步步骤成功之后。

## 输入屏蔽范围与限制
- 当前屏蔽机制只覆盖 ViceHook 枚举到的已加载 ASI 插件键盘回调，不保证屏蔽 VISE 管理的 Luau/插件事件订阅者。
- 默认 `require_complete=1`：任何目标 ASI 无法建立输入所有权时，拒绝进入原生接管，避免静默地只屏蔽一部分插件。可在 INI 中关闭严格模式，但可能留下快捷键冲突。
- 进入接管后新加载/重新加载的 ASI 不会自动加入当前屏蔽集合；退出并重新进入接管可重新枚举。

## 构建与验证状态
- 源码包含 29 项 Rust 单元测试（此前 26 项 + 新增 3 项鼠标队列测试）。
- 在 Windows x64 + Visual Studio 2022 Build Tools + Rust 工具链环境下运行 `BUILD_P2_6.ps1`；构建前请查看 `dist/BUILD_STATUS_CN.txt`，只有状态为 `Windows build completed` 才表示 `dist/` 中的二进制为本次构建产物。
- GTA VI 实机回归、ViceHook 插件重载和输入屏蔽兼容性仍需按 `TEST_CHECKLIST_CN.md` 实机确认。
- 本包是 v0.0.4 RC2 源码候选，不替换已验证的 v0.0.3 稳定版本；发布前请保留 v0.0.3 备份。