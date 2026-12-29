$ErrorActionPreference='Stop'
$root=$PSScriptRoot
cmake -S $root -B (Join-Path $root 'build') -G 'Visual Studio 17 2022' -A x64
if($LASTEXITCODE -ne 0){throw 'CMake configure failed'}
cmake --build (Join-Path $root 'build') --config Release
if($LASTEXITCODE -ne 0){throw 'Native input ASI build failed'}
$out=Join-Path $root 'build\Release\PhoneKitNativeInput.asi'
if(!(Test-Path $out)){throw 'ASI output missing'}
Write-Host "Built: $out" -ForegroundColor Green
