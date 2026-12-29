# Notices

RealWeb modification: MIT OR Apache-2.0, copyright/credits as listed below.
Based on phone-kit (MIT OR Apache-2.0). RealWeb v0.0.3 modifications by oyy; original phone-kit by dazacode.
The package contains no Rockstar Games or Take-Two content.

## Bundled third-party components

- VISE Developer SDK header (`vise.h` / VISE ABI definitions), from VISE (letilav0/VISE), MIT License,
  Copyright (c) 2026 letilav0. Full text: `licenses/VISE-SDK-MIT.txt`. Only the SDK header/ABI is used;
  the VISE runtime itself is not bundled in this archive.
- ViceHook SDK headers and import library (`native-input/SDK/`) are retained for compiling the native
  input ASI. They belong to their respective authors and are not modified by RealWeb.
- `shadcn-vi` phone SDK files (`scripts/phone_kit/sdk/shadcn-vi/shadcn-vi.css` and `shadcn-vi.js`),
  part of phone-kit, marked MIT OR Apache-2.0 in their headers, styling after shadcn/ui
  (https://ui.shadcn.com) and matching shadcn-vi (https://github.com/dazacode/shadcn-vi).
  See `licenses/shadcn-vi-NOTICE.txt`.
- Lucide icon shapes embedded in `shadcn-vi.js`, ISC License, Copyright (c) Lucide Contributors and
  portions (c) Cole Bemis 2013-2022 as part of Feather (MIT). Full text: `licenses/Lucide-ISC.txt`.
- Rust dependencies statically linked into `phone-kit-host.exe`: the 28 crates recorded in
  `host/Cargo.lock` (itoa, memchr, proc-macro2, quote, serde, serde_core, serde_derive, serde_json,
  syn, thiserror, thiserror-impl, unicode-ident, webview2-com, webview2-com-macros,
  webview2-com-sys, windows, windows-collections, windows-core, windows-future, windows-implement,
  windows-interface, windows-link, windows-numerics, windows-result, windows-strings,
  windows-threading, zmij). Their license texts are bundled in `licenses/RUST_CRATES_LICENSES.txt`.

## Design/technique credits (no third-party code copied)

- How a script render target is put on the handset (find the phone in the hand, allocate, swap with
  `_UPDATE_RENDER_TARGET_ON_ENTITY`, give the original back) was worked out by vise-trailer and
  Palmshift (Piixell/Palmshift), both GPL-3.0. phone-kit's own implementation was written
  independently; no Palmshift or vise-trailer code is included in this package.
- The list of controls blocked while an app is open is the one Palmshift documented.
- Money buckets (`VISE::_ADD_CASH`, the bank and wallet keys) are from VISE's Luau cookbook.

## External runtimes NOT bundled in this archive

- Microsoft Edge WebView2 Runtime (Evergreen): required at run time by `phone-kit-host.exe`.
  It is a Microsoft system component and is not redistributed here.
- Microsoft Visual C++ Redistributable for Visual Studio 2015-2022 x64: required by
  `phone-kit-host.exe` (`VCRUNTIME140.dll` / `VCRUNTIME140_1.dll` and Universal CRT). Not bundled.
- VISE (vise_core.dll and runtime) 0.5.2 or newer: required host framework for `phone-kit.asi`.
  Not bundled.
- ViceHook: required native ASI loader for `PhoneKitNativeInput.asi`. Not bundled.

Grand Theft Auto, GTA and iFruit are trademarks of their owners and are used only to identify
compatibility. This is an unofficial community project, not affiliated with or endorsed by
Rockstar Games or Take-Two Interactive.