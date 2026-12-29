# PhoneKit 原生键鼠桥接协议（P2.6 开发阶段）

命名管道：`\\.\pipe\PhoneKitNativeInput`，双向 UTF-8 JSON-lines/控制行。Host -> ASI：`ARM 1\n` / `ARM 0\n` / `QUIT\n`。ASI -> Host：`native_mode`、`native_mouse`、`native_key` JSON 行。鼠标坐标为 0..65535 归一化坐标；buttons 位 0/1/2 分别为左/右/中键；wheel 为 WHEEL_DELTA 增量。VK_DOWN 在原生键盘回调中按下沿切换，键鼠接管期间由 inputOwnerPush 屏蔽游戏键盘、鼠标和指针，退出时 inputOwnerPop。

**注意：此目录是原生 ASI 桥接模块的开发实现，尚未完成 Host 端命名管道客户端、WebView2 事件分发和 Luau 模式同步；因此当前不能单独安装使用。** 编译前需确认随附的 ViceHook SDK 与实际运行版本兼容。
