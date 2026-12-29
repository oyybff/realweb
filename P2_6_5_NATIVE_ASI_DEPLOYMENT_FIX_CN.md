# P2.6.5 原生 ASI 部署路径修正

## 本次发现
上一版 `BUILD_P2_6.ps1` 把 `PhoneKitNativeInput.asi` 复制到了 `dist\dazacode.phone-kit\plugins`。但该文件是 ViceHook 原生 ASI，不是 VISE 插件；只部署 VISE mod 文件夹时，ViceHook 不一定会加载它。原生 ASI 未加载时，↓ 热键回调、输入拦截和网页光标消息全部不存在，表现就是按 ↓ 完全没反应。

## 修复
- 构建脚本仍把原生 ASI 留在 dist 中便于备份。
- 额外复制到 ViceHook mods 目录，默认 `E:\vodka-continued-win64\mods`。
- 可用 `-ViceHookModsPath "实际目录"` 覆盖默认路径。
- 目标目录不存在时构建脚本会明确报错，避免误以为已部署完成。

## 当前状态
本次是部署路径修复和文档修订；没有执行 Windows/MSVC 编译，也没有 GTA VI 实机验证。若正确部署后仍无响应，下一步必须检查 ViceHook.log 是否出现 PhoneKitNativeInput 加载记录，以及 Host 是否连接 `\\.\pipe\PhoneKitNativeInput` 并发送 `ARM 1`。
