#!/usr/bin/env python3
# Generate RealWeb quick-access buttons from .url files in ./快速访问.
from pathlib import Path
import re, html, sys

ROOT = Path(__file__).resolve().parent
FOLDER = ROOT / "快速访问"
TARGETS = [
    ROOT / "mod/dazacode.phone-kit/scripts/phone_kit/apps/realweb/index.html",
    ROOT / "dist/dazacode.phone-kit/scripts/phone_kit/apps/realweb/index.html",
    # 游戏内实际加载的页面（装好即生效，不用再手动复制）
    Path(r"E:\vodka-continued-win64\scripts\phone_kit\apps\realweb\index.html"),
]
def read_shortcut(path):
    text = path.read_text(encoding="utf-8-sig", errors="replace")
    match = re.search(r"(?im)^\s*URL\s*=\s*(https?://\S+)\s*$", text)
    if not match:
        return None
    url = match.group(1).strip()
    if not url.lower().startswith(("http://", "https://")):
        return None
    label = path.stem.strip() or "网站"
    return label, url

items = []
skipped = []
for file in sorted(FOLDER.glob("*.url"), key=lambda p: p.name.lower()):
    item = read_shortcut(file)
    if item:
        items.append(item)
    else:
        skipped.append(file.name)
if not items:
    print("没有找到有效的 .url 快捷方式；请在“快速访问”文件夹中添加 .url 文件。")
    sys.exit(1)
buttons = "\n".join(
    f'<button data-url="{html.escape(url, quote=True)}">{html.escape(label)}</button>'
    for label, url in items
)
updated_list = []
missing_list = []
for target in TARGETS:
    if not target.exists():
        missing_list.append(str(target))
        continue
    source = target.read_text(encoding="utf-8")
    pattern = r"<!-- QUICK_ACCESS_BEGIN -->.*?<!-- QUICK_ACCESS_END -->"
    replacement = "<!-- QUICK_ACCESS_BEGIN -->\n" + buttons + "\n<!-- QUICK_ACCESS_END -->"
    updated, count = re.subn(pattern, lambda _: replacement, source, count=1, flags=re.S)
    if count != 1:
        raise SystemExit(f"找不到快速访问标记：{target}")
    target.write_text(updated, encoding="utf-8")
    updated_list.append(str(target))
print(f"已生成 {len(items)} 个快速访问入口：")
for label, url in items: print(f" - {label}: {url}")
if skipped:
    print("以下 .url 不是 http/https 网址，已跳过：" + "、".join(skipped))
print("已更新：")
for t in updated_list: print(" - " + t)
for m in missing_list: print("未找到，跳过：" + m)
