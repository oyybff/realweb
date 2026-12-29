# P2.6.9 Named Pipe 与键盘 Hook 诊断版

## 独立日志
ASI 会直接写入 `%TEMP%\\PhoneKitNativeInput.log`，不依赖 Host 或命名管道。记录 ASI 脚本启动、键盘 Hook 注册、CreateNamedPipeW 成败、等待/连接 Host、ARM 收发、↓/R Hook 收到、输入所有权获取失败、模式切换及断线。

## Host 日志
Host 的 `phone_kit_host.log` 增加命名管道连接重试（每 5 秒限频）、连接成功、ARM 1/0 发送成功或失败、管道断开记录。

## 关键判断
- `pipe_create_failed`：ASI 创建命名管道失败。
- `pipe_waiting` 长期存在而无 `pipe_connected`：Host 未连上。
- `pipe_connected` 有但无 `arm_received`：Host 未成功发送 ARM。
- `arm_received ARM 1` 有但无 `keyboard_hook_received vk=40`：键盘 Hook 未收到 ↓ 或键值异常。
- `down_received` 有但 `native_mode_enabled` 没有：检查 inputOwnerPush / 输入所有权 API。
- `native_mode_enabled` 有但网页无光标：才继续查 Host 收到 native_mode、页面光标显示与输入注入链路。

## 日志位置
- ASI 独立日志：`%TEMP%\\PhoneKitNativeInput.log`
- Host 日志：`phone_kit_host.log`（仍位于模组原有日志目录）

本版只增加诊断，不宣称修复输入接管。未执行 Windows/MSVC 或 Rust 编译，也未进行 GTA VI 实机验证。
