$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$rustup = Get-Command rustup.exe -ErrorAction Stop
$installedTargets = & rustup target list --installed --toolchain stable-x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) {
    throw 'Unable to query the installed Rust targets.'
}
if ($installedTargets -notcontains $target) {
    throw "Rust target $target is missing. Install it with: rustup target add --toolchain stable-x86_64-pc-windows-msvc $target"
}

Push-Location $root
try {
    & $rustup.Source run stable-x86_64-pc-windows-msvc cargo build --locked --release --target $target
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo build failed with exit code $LASTEXITCODE."
    }

    $outputDirectory = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force $outputDirectory | Out-Null
    $builtExecutable = Join-Path $root "target\$target\release\native_video_wallpaper.exe"
    $deliverable = Join-Path $outputDirectory 'NativeVideoWallpaper.exe'
    Copy-Item -LiteralPath $builtExecutable -Destination $deliverable -Force
    Write-Output "Built $deliverable"
}
finally {
    Pop-Location
}
