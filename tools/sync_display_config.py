#!/usr/bin/env python3
"""Generate the Rust display constants and sync the VISE runtime from display.toml."""
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
CONFIG = ROOT / "display.toml"


def read_values(path: Path):
    values = {}
    in_display = False
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        if line.startswith("[") and line.endswith("]"):
            in_display = line == "[display]"
            continue
        if in_display and "=" in line:
            k, v = (x.strip() for x in line.split("=", 1))
            values[k] = v.strip('"\'')
    required = ("render_width", "render_height", "css_width", "css_height", "device_scale_factor", "capture_fps")
    missing = [k for k in required if k not in values]
    if missing:
        raise ValueError("display.toml missing: " + ", ".join(missing))
    out = {
        "render_width": int(values["render_width"]),
        "render_height": int(values["render_height"]),
        "css_width": int(values["css_width"]),
        "css_height": int(values["css_height"]),
        "device_scale_factor": float(values["device_scale_factor"]),
        "capture_fps": int(values["capture_fps"]),
    }
    if out["render_width"] <= 0 or out["render_height"] <= 0 or out["css_width"] <= 0 or out["css_height"] <= 0 or out["capture_fps"] <= 0:
        raise ValueError("all display dimensions must be positive")
    if abs(out["render_width"] / out["css_width"] - out["device_scale_factor"]) > 1e-6:
        raise ValueError("render_width / css_width must equal device_scale_factor")
    if abs(out["render_height"] / out["css_height"] - out["device_scale_factor"]) > 1e-6:
        raise ValueError("render_height / css_height must equal device_scale_factor")
    return out


def main():
    v = read_values(CONFIG)
    rust = f'''//! Generated from ../../display.toml by tools/sync_display_config.py. Do not edit by hand.\npub const RENDER_WIDTH: i32 = {v["render_width"]};\npub const RENDER_HEIGHT: i32 = {v["render_height"]};\npub const CSS_WIDTH: f64 = {v["css_width"]}.0;\npub const CSS_HEIGHT: f64 = {v["css_height"]}.0;\npub const DEVICE_SCALE_FACTOR: f64 = {v["device_scale_factor"]};\npub const CAPTURE_INTERVAL_MS: u64 = {max(1, round(1000 / v["capture_fps"]))};\n'''
    (ROOT / "host/src/display.rs").write_text(rust, encoding="utf-8")

    runtime = ROOT / "mod/dazacode.phone-kit/scripts/phone_kit_runtime.luau"
    source = runtime.read_text(encoding="utf-8")
    source, count = re.subn(
        r"local W, H = \d+, \d+",
        f"local W, H = {v['render_width']}, {v['render_height']}",
        source,
        count=1,
    )
    if count != 1:
        raise RuntimeError("could not locate Luau Render Target dimensions")
    source = source.replace('local VERSION = "0.3.0"', 'local VERSION = "0.3.1"', 1)
    runtime.write_text(source, encoding="utf-8", newline="\n")
    print(f"Display config synced: RT={v['render_width']}x{v['render_height']}, CSS={v['css_width']}x{v['css_height']}, DPR={v['device_scale_factor']}, capture={v['capture_fps']}fps")


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print(f"display config sync failed: {exc}", file=sys.stderr)
        sys.exit(1)
