param([string]$ViceHookModsPath = 'E:\vodka-continued-win64\mods')
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$distPlugins = Join-Path $root 'dist\dazacode.phone-kit\plugins'
Write-Host '[0/4] Syncing canonical display.toml into Rust and Luau sources...'
$syncScript = Join-Path $root 'tools\sync_display_config.py'
if (Get-Command py -ErrorAction SilentlyContinue) {
    & py -3 $syncScript
} elseif (Get-Command python -ErrorAction SilentlyContinue) {
    & python $syncScript
} else {
    throw 'Python 3 is required to sync display.toml before building.'
}
if ($LASTEXITCODE -ne 0) { throw 'display config sync failed' }
New-Item -ItemType Directory -Force -Path $distPlugins,(Join-Path $distPlugins 'PhoneKit') | Out-Null

Write-Host '[1/4] Building VISE phone-kit plugin...'
cmd /c (Join-Path $root 'plugin\build.cmd')
if ($LASTEXITCODE -ne 0) { throw 'phone-kit.asi build failed' }
Copy-Item (Join-Path $root 'plugin\out\phone-kit.asi') (Join-Path $distPlugins 'phone-kit.asi') -Force

Write-Host '[2/4] Building WebView2 Host...'
Push-Location (Join-Path $root 'host')
try { cargo build --release; if ($LASTEXITCODE -ne 0) { throw 'phone-kit-host build failed' } }
finally { Pop-Location }
Copy-Item (Join-Path $root 'host\target\release\phone-kit-host.exe') (Join-Path $distPlugins 'PhoneKit\phone-kit-host.exe') -Force

Write-Host '[3/4] Building ViceHook native input ASI...'
powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $root 'native-input\BUILD_NATIVE_INPUT.ps1')
if ($LASTEXITCODE -ne 0) { throw 'PhoneKitNativeInput ASI build failed' }
$nativeAsi = Join-Path $root 'native-input\build\Release\PhoneKitNativeInput.asi'
Copy-Item $nativeAsi (Join-Path $distPlugins 'PhoneKitNativeInput.asi') -Force

# The native module is a ViceHook ASI, not a VISE plugin. Stage it in ViceHook's
# actual mods loader directory as well; copying it only into dist\...\plugins
# leaves the ↓ handler unloaded.
if (!(Test-Path $ViceHookModsPath -PathType Container)) {
    throw "ViceHook mods directory not found: $ViceHookModsPath. Pass -ViceHookModsPath <actual ViceHook mods folder>."
}
Copy-Item $nativeAsi (Join-Path $ViceHookModsPath 'PhoneKitNativeInput.asi') -Force

# [4/4] Keep the deployable Luau runtime and canonical display config in sync with this source.
$distRoot = Join-Path $root 'dist\dazacode.phone-kit'
$runtimeSource = Join-Path $root 'mod\dazacode.phone-kit\scripts\phone_kit_runtime.luau'
$runtimeTarget = Join-Path $distRoot 'scripts\phone_kit_runtime.luau'
New-Item -ItemType Directory -Force -Path (Split-Path $runtimeTarget) | Out-Null
Copy-Item $runtimeSource $runtimeTarget -Force
Copy-Item (Join-Path $root 'display.toml') (Join-Path $distRoot 'display.toml') -Force

Write-Host "RealWeb HD build complete (1035x1809). VISE package: $distPlugins ; ViceHook ASI: $ViceHookModsPath" -ForegroundColor Green
