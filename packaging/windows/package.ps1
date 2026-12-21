$ErrorActionPreference = 'Stop'
$stage = Join-Path (Get-Location) "target/velopack/$env:RELEASE_PLATFORM"
$output = Join-Path (Get-Location) 'target/release-assets'
New-Item -ItemType Directory -Force $stage, $output | Out-Null
Copy-Item "target/$env:RUST_TARGET/release/FlexyPad.exe", LICENSE $stage
$runtime = $env:RELEASE_PLATFORM.Replace('windows-', 'win-')
vpk pack --packId FlexyPad --packVersion $env:RELEASE_VERSION --packDir $stage `
    --mainExe FlexyPad.exe --runtime $runtime --channel $env:RELEASE_PLATFORM `
    --packAuthors 'Sergey Gulyaev' --shortcuts StartMenuRoot `
    --icon assets/flexypad.ico --outputDir $output
if ($LASTEXITCODE -ne 0) { throw 'Velopack packaging failed.' }
