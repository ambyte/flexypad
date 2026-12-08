$ErrorActionPreference = 'Stop'

$version = $env:RELEASE_VERSION
$platform = $env:RELEASE_PLATFORM
$architecture = switch ($platform) {
    'windows-x64' { 'x64os' }
    'windows-arm64' { 'arm64' }
    default { throw "Unsupported Windows package platform: $platform" }
}
$root = (Get-Location).Path
$binary = Join-Path $root "target/$env:RUST_TARGET/release/FlexyPad.exe"
$output = Join-Path $root 'target/release-assets'
New-Item -ItemType Directory -Force $output | Out-Null
$baseName = "FlexyPad-$version-$platform"

$iscc = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source
if (-not $iscc) {
    $iscc = @(${env:ProgramFiles(x86)}, $env:ProgramFiles, $env:ProgramW6432) |
        Where-Object { $_ } |
        ForEach-Object { Join-Path $_ 'Inno Setup 6/ISCC.exe' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
        Select-Object -First 1
}
if (-not $iscc) {
    throw 'Inno Setup 6.3 or newer (ISCC.exe) is required.'
}

$installer = Join-Path $PSScriptRoot 'FlexyPad.iss'
& $iscc "/DAppVersion=$version" "/DAppArch=$architecture" "/DAppBinary=$binary" "/O$output" "/F$baseName-setup" $installer
if ($LASTEXITCODE -ne 0) {
    throw "Inno Setup failed with exit code $LASTEXITCODE."
}
Compress-Archive -LiteralPath $binary, (Join-Path $root 'LICENSE') `
    -DestinationPath (Join-Path $output "$baseName-portable.zip") -Force
