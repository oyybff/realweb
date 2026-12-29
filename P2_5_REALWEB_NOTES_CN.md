# GTA6 RealWeb P2.5 — phone-kit Render Target 集成版

## 本版改动
- 以 phone-kit 0.3.0 的 VISE 插件 + Luau Runtime + WebView2 Host 为底座。
- 保留 phone-kit 已实现的手机实体识别、分配 Render Target、切换手机屏幕 RT、`SET_TEXT_RENDER_ID` 绘制、退出时恢复原 RT 的流程。
- 新增 RealWeb 手机应用图标和中文地址/搜索入口。
- 新增 `phone.navigate(url)` 页面桥接；Host 仅接受用户主动提交的 HTTP/HTTPS 地址。
- 远程网页不能向本机特权桥接发送 `phone.call` 等消息；页面消息仍限制在 `https://app.phone-kit/` 来源。
- WebView2 用户数据目录为 `%LOCALAPPDATA%\phone-kit\WebView2`。

## 必须知道的限制
1. 这是 Render Target 集成，不是 GPU 直连。phone-kit 的捕获链路仍然是 WebView2 CapturePreview JPEG -> 文件帧 -> VISE picture_load -> 游戏 RT。
2. 当前版本没有把 P2.4 的鼠标坐标、点击、滚轮和虚拟光标接入 VISE RT，因此本包不能宣称鼠标交互已完成。
3. 外部站点的新窗口仍被拦截；只支持 HTTP/HTTPS 主页面导航。
4. 未在此环境用 Windows MSVC/Rust 工具链编译，也未进入 GTA VI 实机验证。

## 构建
在 Windows 安装 VS2022 C++ Build Tools、Rust stable、Git Bash，进入本目录运行：

```sh
sh package.sh
```

产物在 `dist/`。把 `dist/dazacode.phone-kit` 安装到游戏 `mods` 目录；它会注册 RealWeb 手机应用。

## 与原 P2.4 的关系
本版不再使用 P2.4 的 ViceHook `phoneScreenShow` UI 覆盖层作为手机画面出口；手机显示改由 VISE 游戏内手机实体 Render Target 机制负责。P2.4 原工程未被删除，作为鼠标输入桥接参考保留在用户原包中。

## 安装注意
- 先备份并停用旧 P2.4 `RealWeb.asi`，避免旧 UI 覆盖层与新手机 RT 同时运行。
- 本版是 VISE mod（不是旧 ViceHook-only P2.4 ASI）。确认当前 VISE 能加载该 mod，再进行游戏内测试。
- 如果已经安装官方 phone-kit 0.3.0，不要同时安装两个同 ID 版本；用本包替换原包。


## 本次修正：远程网页的后退控制
- phone-kit SDK 只注入 `https://app.phone-kit/` 本地应用；普通 HTTP/HTTPS 网站不会加载该 SDK。
- 旧版虽然把游戏手柄 B 键发成 `pad` 消息，但远程网页没有对应处理器，因此无法执行浏览器后退。
- 本次给 WebView2 远程页面适配脚本增加 B 键后退；游戏键盘 Escape 也执行后退；Backspace 仅在焦点不在输入框/文本区域时执行后退。
- 有浏览历史时调用 `history.back()`；无历史时回到 RealWeb 本地入口页。本地入口页仍由 phone-kit SDK 处理 B 键，返回手机桌面。
- 需要重新构建 `phone-kit-host.exe`。本次只修改源码，未在此环境编译或实机验证。
