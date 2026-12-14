# Release build for development. Copies the app to build/Folio Canvas.exe, where capture modes
# write their PNGs. Toolchain and target directory come from toolchain.ps1 (FOLIO_TARGET sets a
# separate target directory, required for parallel worktrees). For a distributable zip use
# release.ps1 instead.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\toolchain.ps1"
New-Item -ItemType Directory -Force -Path "$repo\build" | Out-Null
Set-Location $PSScriptRoot
$ErrorActionPreference = 'Continue'
cargo build --release --locked 2>&1 | ForEach-Object { "$_" }
if ($LASTEXITCODE) { throw "Build failed" }
Copy-Item "$env:CARGO_TARGET_DIR\release\folio-studio.exe" "$repo\build\Folio Canvas.exe" -Force
