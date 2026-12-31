# RC4.3 Cursor Size Switch（主页「鼠标大小 2X/1X」，基于 RC4.2）

## 需求
1. 删除 RealWeb 主页右上角的「桌面模式」按钮，替换为「鼠标大小：2X / 1X」两个可选项。
2. 2X = RC4.2 默认指针大小（用户截图中的样子）；1X = 缩小为 2X 的一半。
3. 主页最下方的说明文字按实际情况同步修改。

## 修改内容

1. **`mod/dazacode.phone-kit/scripts/phone_kit/apps/realweb/index.html`**
   - 删除 `data-device-mode="desktop"`（桌面模式）按钮，保留「手机模式」作为固定项；新增「鼠标大小」分组与 `2X`/`1X` 两个按钮（`data-cursor-size="2"|"1"`）。
   - 适配 SDK 注入样式（`button{display:block;width:100%}`）：`.mode-switch button` 设为 `width:auto;flex:0 0 auto`，文字 `white-space:nowrap`，避免按钮被拉宽、标签被挤成竖排。
   - 新增逻辑：`loadCursorSize()` 从 `localStorage` 键 `realweb.cursorSize` 读取（'1'→1，否则默认 2）；点击时更新 `.mode-active`/`aria-pressed`、写入 `localStorage`、通过 `window.chrome.webview.postMessage({t:'emit',name:'cursor_size',v:1|2})` 通知宿主，并更新状态文字；页面加载时也会主动上报一次当前值。
   - 底部说明更新为：方向键调出键鼠操作，网页固定为手机模式；鼠标大小可在顶部选 2X（默认）或 1X（一半）；其余键鼠屏蔽、ESC/R 返回规则与 WebView2 登录态说明保留。
   - 未改动 Host 协议与 `mode` 分支（`host/src/main.rs` 未动，无需重新编译）。

2. **`mod/dazacode.phone-kit/scripts/phone_kit_runtime.luau`**
   - 新增 `local cursor_scale = 2`（2 = 2X 默认，1 = 1X 一半）。
   - `draw_native_cursor()`：`h = CURSOR_HEIGHT * (if cursor_scale == 1 then 0.5 else 1)`（62 → 31 UI 单位），`w = h * CURSOR_ASPECT`，尖端坐标与点击命中的对应关系不变。
   - `phone_kit.host` 事件处理 `emit` 分支开头新增：收到 `name == "cursor_size"`（且 `app` 为空或等于当前打开 App）时更新 `cursor_scale`，变化时记录日志 `cursor size 1X (half)` / `cursor size 2X (default)`；原有 `phone_kit.app` 事件转发保持不变。

3. **同步**
   - `dist/dazacode.phone-kit/scripts/phone_kit_runtime.luau`
   - `dist/dazacode.phone-kit/scripts/phone_kit/apps/realweb/index.html`
   - 部署到 `E:\vodka-continued-win64\scripts\phone_kit_runtime.luau` 与 `E:\vodka-continued-win64\scripts\phone_kit\apps\realweb\index.html`。
   - `dist/dazacode.phone-kit/README_安装说明.txt`：操作方式中「手机/桌面模式切换」改为「手机模式与鼠标大小（2X/1X）切换」。
   - `dist/BUILD_STATUS_CN.txt`：更新为 RC4.3 说明（Host/ASI 二进制复用 RC4.2，未重编）。

## 验证（已完成）
- 离线渲染 `phone-kit-host.exe --vise <测试目录> --render realweb --frames 2`：exit=0；截图确认顶部行左「网页模式 [手机模式]」、右「鼠标大小 [2X(高亮)] [1X]」，无挤压竖排；底部说明完整显示到第二段。
- Host 探针（真实 WebView2 用户数据目录，原生鼠标注入）：
  - 首次加载 → `{"app":"realweb","name":"cursor_size","t":"emit","v":2}`；
  - 点击 CSS (317,83) → 日志 `CDP click @317,83 target=BUTTON` → emit `v:1`；
  - 重新打开 → 加载即 emit `v:1`（localStorage 持久化生效）；
  - 点击 CSS (281,83) → emit `v:2`；重新打开 → 加载即 emit `v:2`（测试结束已恢复默认 2X）。

## 待实机确认
- 进入键鼠模式后切换 2X/1X，游戏内指针应在切回 RealWeb 主页/重开游戏后按所选大小绘制（脚本层生效需重新进入游戏；当前正在运行的游戏会话加载的仍是旧版 Luau 脚本）。
- 1X 下点击命中仍对齐（仅缩放绘制尺寸，坐标映射未改）。

## 回滚
- 覆盖回 RC4.2 的 `scripts/phone_kit_runtime.luau`、`scripts/phone_kit/apps/realweb/index.html` 即可（备份在 `%TEMP%\rc43_test\backup\*.rc42`）。
