# P2.6.8 输入接管诊断与 R 返回修复

## 本版修改
- ASI 启动、ARM 1/0、↓ 按键收到/处理、接管状态切换、命名管道断开均发送 `native_status` 诊断消息。
- Host 将管道连接/断开状态和 ASI 诊断消息写入 Host 日志，并转发给 Luau。
- 普通模式 R 增加 ASI 独立备用路径：ASI 收到 R 按下时发送 `return_home`；原 VISE C 插件路径保留。重复关闭请求安全忽略。
- 原生模式下 R 不触发返回桌面，继续按网页键盘事件路径处理。
- Luau 记录 native mode/pipe/R 状态；管道断开时清除本地 native mode 状态。
- 同步 mod 与 dist 两份 Luau runtime。

## 本版仍需实测
- ASI 键盘回调是否能收到 VK_DOWN / R。
- Host 是否成功连接命名管道并持续发送 ARM 1/0。
- VISE `blockGameKey` / `inputOwnerPush` 的游戏输入拦截行为。
- R 是否能关闭网页并回到手机桌面。
- 以上都尚未执行 Windows/MSVC/Rust 编译或 GTA VI 实机测试。
