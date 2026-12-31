# RealWeb v0.0.4 候选版 Windows / GTA VI 回归清单

> 必须先运行 `BUILD_P2_6.ps1`，并确认 `dist/BUILD_STATUS_CN.txt` 已更新为 Windows build completed。以下项目需要用户在 Windows + GTA VI 环境执行；当前交付包没有声称这些项目已通过。

## 1. 构建
- [ ] `BUILD_P2_6.ps1` 全部 6 个阶段成功结束。
- [ ] `cargo test --locked` 29 项全部通过。
- [ ] `dist/BUILD_STATUS_CN.txt` 显示实际构建时间。
- [ ] `dist` 内 EXE/ASI 时间戳更新；`PhoneKitNativeInput.asi` 和 `.ini` 已复制到 ViceHook mods 根目录。

## 2. 鼠标同步专项（RC2 新增）
- [ ] 缓慢移动鼠标，网页虚拟光标与网页实际 hover / hit-test 位置一致。
- [ ] 快速画圆、左右甩动后立即停下；光标应迅速停在最新位置，不应继续追赶旧位置。
- [ ] 快速移动中点击链接、按钮和视频控件，确认可见光标与实际点击位置一致，单击不双触发。
- [ ] 按住左键拖动滚动条/选择文本，再抬起，确认没有残留按键状态。
- [ ] 同时移动鼠标和滚轮，确认滚轮增量完整且方向正确。
- [ ] 高负载下重复快速移动测试，确认 Host 日志没有持续增长的 `mouse dispatch backlog`。

## 3. 原生键鼠接管与输入屏蔽
- [ ] 打开 RealWeb，按 ↓ 进入原生键鼠模式。
- [ ] 鼠标移动、点击、滚轮、键盘输入正常；GTA 视角和人物不跟随网页输入。
- [ ] 测试常用 ViceHook ASI 模组快捷键：默认应在 RealWeb 接管时不响应，退出后恢复。
- [ ] 检查 `%TEMP%\PhoneKitNativeInput.log`：`config_loaded`、`key_shield_result`、`native_mode_enabled`。严格模式下若有 `key_shield_aborted`，不要把它当成接管成功。
- [ ] 再按 ↓ 退出，确认游戏输入与被屏蔽的 ASI 模组快捷键恢复。
- [ ] 在 RealWeb 接管时测试 PrintScreen 和媒体键：默认允许；Win/Alt+Tab/Ctrl+Esc/Alt+F4/Alt+Space 默认屏蔽。
- [ ] 修改 `PhoneKitNativeInput.ini` 的 `exclude_plugins` 或 `enabled`，重启游戏后确认配置生效。被排除插件仍可响应快捷键。
- [ ] 另行检查 VISE 管理的 Luau/插件事件订阅者；当前屏蔽机制不保证覆盖它们。

## 4. 导航键
- [ ] 普通模式外部网页按 R：回到 RealWeb 主页。
- [ ] 普通模式在 RealWeb 主页按 R：返回 GTA 手机桌面。
- [ ] 连续快速按 R：确认 180ms 去重不会吞掉正常的两次操作。
- [ ] 原生键鼠模式按 R：网页正常收到 R，不退出 RealWeb。
- [ ] 原生键鼠模式在有历史记录的外部网页按 ESC：WebView2 后退。
- [ ] 原生键鼠模式在 RealWeb 主页按 ESC：不误退到上一外部网站。
- [ ] 普通模式按 ESC：返回手机桌面，不触发 GTA 暂停菜单。

## 5. 生命周期与稳定性
- [ ] 原生模式下关闭 RealWeb、收起手机、Host 退出：输入所有权自动释放。
- [ ] 原生模式下正常退出游戏：无残留 `PhoneKitNativeInput` 进程/线程。
- [ ] 测试 ViceHook 正常插件重载；确认无卡死、无输入锁残留。
- [ ] 长时间运行并检查 `PhoneKitNativeInput.log`、`phone_kit_host.log`、`vise.log`。

## 6. 稳定基线保护
- [ ] 保留已验证的 v0.0.3 目录和二进制备份，出现异常时可完整回滚。
- [ ] 不覆盖 GitHub 上的 v0.0.3 Release；v0.0.4 只有在 Windows 构建和实机回归通过后再发布。
