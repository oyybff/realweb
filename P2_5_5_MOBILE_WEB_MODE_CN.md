# P2.5.5 移动端网页适配说明

## 本版改动
- 默认使用手机模式打开外部网站。
- 通过 WebView2 `ICoreWebView2Settings2::SetUserAgent` 将当前 Evergreen Edge UA 转换为 Android Mobile UA；Chrome 主版本从当前 WebView2 原始 UA 中提取，避免写死浏览器版本。
- 通过 Chrome DevTools Protocol 设置 `Emulation.setDeviceMetricsOverride`：345x603 CSS viewport、DPR 2、mobile=true。
- 启用 `Emulation.setTouchEmulationEnabled`，最大触点数 5。
- RealWeb 入口增加“手机模式 / 桌面模式”切换。桌面模式恢复原始 WebView2 UA、清除设备指标覆盖并关闭触控模拟。
- GTA 手机 Render Target 仍为 690x1206，不改变现有截图传输和游戏渲染链路。

## 操作
1. 编译并安装本版 host。
2. 打开 GTA 手机中的 RealWeb。
3. 默认即为“手机模式”，然后访问 Google、YouTube、Wikipedia 等网站。
4. 若某网站手机版功能异常，返回 RealWeb 入口，选择“桌面模式”再访问。

## 技术说明
本版不是简单缩放网页。它向 Chromium 提供移动设备视口、Android User-Agent 和触控模拟，使支持响应式设计或移动站点的网站选择手机布局。网站自身没有移动版、强制桌面布局、登录/地区限制或 WebView2 不兼容时，仍可能无法呈现理想效果。

## 验证边界
- 已检查原始 ZIP 输入包完整性。
- 已检查修改后的 mod/dist RealWeb 页面一致。
- 已检查 Rust 修改点与 CDP 调用结构。
- 尚未在 Windows MSVC 环境执行 cargo build，也未在 GTA VI / VISE 实机验证。若编译报错，请回传完整 cargo build 输出；若能编译但网站仍显示桌面版，请回传页面截图和 phone-kit host 日志。
