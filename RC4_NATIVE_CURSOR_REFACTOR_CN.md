# RC4 Native Cursor Refactor（实验版）

## 本版目标
将“可见光标”从 WebView2 页面截图中剥离：网页截图只负责页面内容；Luau 在 GTA 手机 Render Target 上，于页面图像绘制之后叠加独立光标。CDP 鼠标输入仍负责真实网页命中测试、按键和滚轮，不再决定光标何时显示。

## 实现路径
1. ASI 继续高频采样鼠标并向 Host 发送 `native_mouse`。
2. Host 收到采样后立即更新 `native_cursor_*` 最新状态，再独立排队 CDP 输入。
3. 每次 Luau 请求下一帧（`tick`）时，Host 只向 Luau 发一份最新光标快照，不把 500Hz 采样全部塞进 VISE 事件队列。
4. Luau 将最新归一化坐标映射到 1035×1809 Render Target，在网页 JPEG 之上绘制轻量箭头。
5. 注入网页的适配器保留 CSS 坐标供点击 fallback 使用，但不再绘制 DOM 光标。

## 预期效果与边界
- 光标显示不再等待 CDP mouse command 完成，也不再等待下一张 WebView2 JPEG 截图。
- 光标更新仍受 GTA/VISE 游戏帧节奏约束，Host 快照通过 `tick` 合并；它不是 500Hz 屏幕刷新。
- 网页 hover、CSS :hover、滚动和点击命中仍由 CDP/WebView2 驱动，网页内容反馈仍受网页输入及截图节奏影响。
- 该实现尚未在 Windows 编译或 GTA VI 实机验证。必须实测坐标方向、比例、手机边缘裁切、鼠标离开、按下/抬起、退出接管与帧率开销。

## 回归检查
- [ ] 原生模式进入后光标出现；普通模式不显示。
- [ ] 光标跟随鼠标，不受网页截图卡顿影响。
- [ ] 光标四角/边缘坐标映射正确，无超出手机屏幕。
- [ ] 点击网页链接、输入框、视频控件时命中位置与可见光标一致。
- [ ] 左/右/中键、滚轮仍正常；拖动时按下/抬起不丢失。
- [ ] ↓ 退出后光标立即隐藏，游戏鼠标输入恢复。
- [ ] 导航、刷新、返回、手机收起和 Host 重启后状态正确。

## 安全提示
本包是 RC4 实验源码候选，不替换用户已实机验证的 v0.0.3 稳定基线。`dist` 中预编译二进制仍来自 RC3，不能直接安装作为 RC4；需在 Windows 按 BUILD_P2_6.ps1 重编全部三个二进制，再进行实机回归。

## Windows 重编命令
在源码根目录打开 PowerShell，执行（按当前 VODKA Continued 安装路径）：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\BUILD_P2_6.ps1 -ViceHookModsPath 'E:\vodka-continued-win64\mods'
```

构建后先检查 `dist/BUILD_STATUS_CN.txt` 是否为本次构建成功状态，再核对三个 EXE/ASI 的时间戳与构建日志；只有完成构建后才把 `dist/dazacode.phone-kit/` 安装到 VISE mods 目录。随后按上面的回归清单测试。若构建失败，不要部署 `dist` 中现有的 RC3 二进制。
