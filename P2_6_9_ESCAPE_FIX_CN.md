# P2.6.9a 字符串转义修正版

仅修正 native-input/ASI/plugin.cpp 中两处 C/C++ 字符串转义：
- reportStatus 的 JSON 字符串改为标准 C 字符串转义，运行时输出合法 JSON 与真实换行。
- localLog 的行尾改为真实 CRLF，不再写入字面反斜杠字符。

没有修改输入接管逻辑。未执行 MSVC 编译、Rust 编译或游戏实测。
