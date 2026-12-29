# RealWeb for GTA 6

GTA 6 游戏内手机网页浏览器模组，基于 dazacode 的 phone-kit 二次开发。RealWeb 通过 WebView2 加载真实网页，并把页面绘制到游戏内手机屏幕上。

## 当前版本

- 版本：v0.0.3
- 屏幕输出：1035×1809 原生分辨率
- 已验证环境：GTA 6 Xbox 构建 v1.0.2.1、VODKA Continued 1.1.3、VISE 0.5.2 及以上
- 操作系统：Windows 10 / Windows 11 x64

> 本仓库提供源码与开发配置；普通玩家请在右侧“发行”页面下载已打包好的安装包，不要直接从源码目录复制文件进游戏。

## 功能

- 1035×1809 高清网页渲染，支持设备自动缩放
- 地址栏导航，支持手机视图 / 桌面视图切换
- 内置快速访问入口：Bing、Google、Wikipedia、YouTube、哔哩哔哩、抖音
- 原生键鼠操控模式，指针灵敏度已校准
- CDP Screencast 帧采集；异常时自动回退到 CapturePreview
- 安全退出与宿主崩溃恢复
- 支持网页滚动、基础表单输入和常规网页浏览

## 运行要求

- VISE 0.5.2 或更高版本
- ViceHook，用于加载原生输入 ASI 插件
- Microsoft Edge WebView2 Runtime
- Visual C++ 2015–2022 x64 运行库

## 目录结构

- `host/`：Rust WebView2 宿主程序，负责网页加载、截图采集、输入转发和帧同步
- `plugin/`：VISE C 插件，负责把宿主画面接入手机屏幕
- `mod/dazacode.phone-kit/`：手机端 Luau 运行时、RealWeb 页面和 SDK 文件
- `native-input/`：ViceHook 原生输入 ASI、通信协议和构建脚本
- `examples/`：phone-kit 示例应用
- `docs/`：上游说明、设计文档和图片资源
- `licenses/`：第三方组件许可与署名文件

## 操作说明

- 默认模式：方向键导航，确认键打开链接
- 按 `↓`（方向下键）切换键鼠模式，再次按下退出
- 按 `R` 返回 RealWeb 主页
- 按 `ESC` 安全关闭浏览器

## 已知限制

- 浏览器帧率跟随游戏基础渲染帧率，不会独立解锁高帧率
- 视频、动画、脚本密集的动态网站会造成游戏内帧率下降
- 结构过重或兼容性特殊的网页可能出现布局、输入或播放问题
- 采集异常回退在无效帧持续约 1.8 秒后触发，用于保证运行稳定性

## 安装说明

普通玩家使用发行页的 `RealWeb_v0.0.3_ModPackage.zip`，安装步骤见压缩包内的 `README_安装说明.txt`。

源码目录用于编译和二次开发；不同加载器环境的 ASI、VISE 模组目录位置不同，发布包说明中已按实际环境示例区分原始游戏目录、VODKA 目录、VISE 模组目录和 ViceHook 原生 ASI 目录。

## 版权与致谢

RealWeb 修改部分由 **oyy** 开发；项目基于 dazacode 的 phone-kit 运行时构建。

- 上游 phone-kit：MIT OR Apache-2.0
- 本仓库保留上游版权声明、`NOTICE.md` 和第三方许可文本
- VISE SDK、Lucide 图标、shadcn-vi 及 Rust 依赖的署名与许可见 `licenses/` 与 `NOTICE.md`
- 本项目不包含 Rockstar Games 或 Take-Two Interactive 的素材；GTA、iFruit 等商标仅用于说明兼容性

## 许可证

新增代码采用 MIT 许可证；项目同时保留上游所使用的 MIT OR Apache-2.0 许可组合。完整许可文本见根目录 `LICENSE-MIT`、`LICENSE-APACHE` 和 `licenses/`。
