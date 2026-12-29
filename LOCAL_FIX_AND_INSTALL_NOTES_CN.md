# P2.5 RealWeb 本地修正与安装记录（2026-12-28）

相对原作者 zip（E:\GTA6_RealWeb_P2_5_PhoneKitRT_Source.zip），本包只改了 2 个资源文件，未改任何代码：

- `mod/dazacode.phone-kit/scripts/phone_kit/apps/realweb/app.json`：新增 `"icon": "icon.png"`（原来只有 label / entry）。
- `mod/dazacode.phone-kit/scripts/phone_kit/apps/realweb/icon.png`：新增 128x128 图标（蓝底渐变 + 白色 RW）。
- 同样的两份文件也同步进 `dist/dazacode.phone-kit/scripts/phone_kit/apps/realweb/`。

原因：VISE 1.1.0 的 phone.app_add 对无图标（icon_key=nil）的调用返回 invalid_arg，日志为 `[phone-kit] tile for realweb refused: invalid_arg`；补上图标后与其他能显示的模组一致。

本包 vs 原包额外包含的内容：
- `dist/`：已在本机编译好的产物（dazacode.phone-kit / phone-wallet / phone-vi-menu）。
- `plugin/out/phone-kit.asi`、`host/target` 已移除以减小体积（host/target 是 178MB 的 Rust 构建缓存，用 `cargo build --release --locked` 可重新生成）。

本机实际安装位置（该游戏的 VISE 1.1.0 只认这种松散布局，不读 mods\ 下的 mod.json）：
- `E:\vodka-continued-win64\plugins\phone-kit.asi`
- `E:\vodka-continued-win64\plugins\PhoneKit\phone-kit-host.exe`
- `E:\vodka-continued-win64\scripts\phone_kit_runtime.luau`
- `E:\vodka-continued-win64\scripts\phone_kit\`（apps/realweb + sdk）

编译环境：VS2022 BuildTools MSVC 14.44（C 插件）+ Rust 1.101 / cargo（host）。
