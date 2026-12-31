param([string]$ViceHookModsPath = 'E:\vodka-continued-win64\mods')
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$statusPath = Join-Path $root 'dist\BUILD_STATUS_CN.txt'
New-Item -ItemType Directory -Force -Path (Split-Path $statusPath) | Out-Null
$buildStage = 'initializing'
@"
Build status: BUILD IN PROGRESS
Started: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss K')
Target: x64 / GTA6 Xbox build 1.0.2.1 / 1035x1809
Do not install dist binaries until this file says Windows build completed.
"@ | Set-Content -Encoding UTF8 $statusPath
try {
$distPlugins = Join-Path $root 'dist\dazacode.phone-kit\plugins'
$buildStage = 'display config sync'
Write-Host '[0/6] Syncing canonical display.toml into Rust and Luau sources...'
$syncScript = Join-Path $root 'tools\sync_display_config.py'
if (Get-Command py -ErrorAction SilentlyContinue) {
    & py -3 $syncScript
} elseif (Get-Command python -ErrorAction SilentlyContinue) {
    & python $syncScript
} else {
    throw 'Python 3 is required to sync display.toml before building.'
}
if ($LASTEXITCODE -ne 0) { throw 'display config sync failed' }
$buildStage = 'quick-access generation'
Write-Host 'Generating RealWeb quick-access buttons...'
if (Get-Command py -ErrorAction SilentlyContinue) {
    & py -3 (Join-Path $root '生成快速访问.py')
} elseif (Get-Command python -ErrorAction SilentlyContinue) {
    & python (Join-Path $root '生成快速访问.py')
} else {
    throw 'Python 3 is required to generate RealWeb quick-access buttons.'
}
if ($LASTEXITCODE -ne 0) { throw 'quick-access generation failed' }
New-Item -ItemType Directory -Force -Path $distPlugins,(Join-Path $distPlugins 'PhoneKit') | Out-Null

$buildStage = 'VISE phone-kit plugin build'
Write-Host '[1/6] Building VISE phone-kit plugin...'
cmd /c (Join-Path $root 'plugin\build.cmd')
if ($LASTEXITCODE -ne 0) { throw 'phone-kit.asi build failed' }
Copy-Item (Join-Path $root 'plugin\out\phone-kit.asi') (Join-Path $distPlugins 'phone-kit.asi') -Force

$buildStage = 'Rust Host unit tests'
Write-Host '[2/6] Running Rust Host unit tests...'
Push-Location (Join-Path $root 'host')
try { cargo test --locked; if ($LASTEXITCODE -ne 0) { throw 'Host unit tests failed' } }
finally { Pop-Location }

$buildStage = 'WebView2 Host build'
Write-Host '[3/6] Building WebView2 Host...'
Push-Location (Join-Path $root 'host')
try { cargo build --release --locked; if ($LASTEXITCODE -ne 0) { throw 'phone-kit-host build failed' } }
finally { Pop-Location }
Copy-Item (Join-Path $root 'host\target\release\phone-kit-host.exe') (Join-Path $distPlugins 'PhoneKit\phone-kit-host.exe') -Force

$buildStage = 'ViceHook NativeInput ASI build'
Write-Host '[4/6] Building ViceHook native input ASI...'
powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $root 'native-input\BUILD_NATIVE_INPUT.ps1')
if ($LASTEXITCODE -ne 0) { throw 'PhoneKitNativeInput ASI build failed' }
$nativeAsi = Join-Path $root 'native-input\build\Release\PhoneKitNativeInput.asi'
Copy-Item $nativeAsi (Join-Path $distPlugins 'PhoneKitNativeInput.asi') -Force
Copy-Item (Join-Path $root 'native-input\PhoneKitNativeInput.ini') (Join-Path $distPlugins 'PhoneKitNativeInput.ini') -Force

# The native module is a ViceHook ASI, not a VISE plugin. Stage it in ViceHook's
# actual mods loader directory as well; copying it only into dist\...\plugins
# leaves the ↓ handler unloaded.
if (!(Test-Path $ViceHookModsPath -PathType Container)) {
    throw "ViceHook mods directory not found: $ViceHookModsPath. Pass -ViceHookModsPath <actual ViceHook mods folder>."
}
# Deployment to the live ViceHook directory is deliberately deferred until all build and
# staging steps have succeeded, preventing a partial update if a later stage fails.

# [5/6] Keep the deployable Luau runtime and canonical display config in sync with this source.
$buildStage = 'Luau runtime and display config staging'
$distRoot = Join-Path $root 'dist\dazacode.phone-kit'
$runtimeSource = Join-Path $root 'mod\dazacode.phone-kit\scripts\phone_kit_runtime.luau'
$runtimeTarget = Join-Path $distRoot 'scripts\phone_kit_runtime.luau'
New-Item -ItemType Directory -Force -Path (Split-Path $runtimeTarget) | Out-Null
Copy-Item $runtimeSource $runtimeTarget -Force
Copy-Item (Join-Path $root 'display.toml') (Join-Path $distRoot 'display.toml') -Force

$buildStage = 'ViceHook deployment'
Copy-Item $nativeAsi (Join-Path $ViceHookModsPath 'PhoneKitNativeInput.asi') -Force
Copy-Item (Join-Path $root 'native-input\PhoneKitNativeInput.ini') (Join-Path $ViceHookModsPath 'PhoneKitNativeInput.ini') -Force

$buildStage = 'final build status'
$stamp = Get-Date -Format 'yyyy-MM-dd HH:mm:ss K'
@"
Build status: Windows build completed by BUILD_P2_6.ps1
Build time: $stamp
Target: x64 / GTA6 Xbox build 1.0.2.1 / 1035x1809
Artifacts staged in dist and ViceHook mods path:
- phone-kit.asi
- PhoneKit\phone-kit-host.exe
- PhoneKitNativeInput.asi
- PhoneKitNativeInput.ini
This file is updated only after all build and staging steps succeed.
"@ | Set-Content -Encoding UTF8 (Join-Path $root 'dist\BUILD_STATUS_CN.txt')

Write-Host "RealWeb HD build complete (1035x1809). VISE package: $distPlugins ; ViceHook ASI + INI: $ViceHookModsPath" -ForegroundColor Green
} catch {
    $failure = $_.Exception.Message
    @"
Build status: BUILD FAILED
Failed stage: $buildStage
Failed time: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss K')
Error: $failure
Do not install dist binaries as a complete build. Fix the error and rerun BUILD_P2_6.ps1.
"@ | Set-Content -Encoding UTF8 $statusPath
    throw
}
