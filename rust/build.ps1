# Release build for this machine's local toolchain. Copies the app to build/Folio Canvas.exe.
# Set FOLIO_TARGET to build into a separate target directory (required for parallel worktrees).
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot/..
if (!(Test-Path U:\FolioBuild)) { New-Item -ItemType Junction -Path U:\FolioBuild -Target "$PWD\build\rust" | Out-Null }
$env:CARGO_HOME = "U:\FolioBuild\cargo"; $env:RUSTUP_HOME = "U:\FolioBuild\rustup"; $env:TEMP = $env:TMP = "U:\FolioBuild"
$env:Path = "U:\FolioToolchain\mingw64\bin;$env:CARGO_HOME\bin;$env:Path"
$env:CARGO_TARGET_DIR = if ($env:FOLIO_TARGET) { $env:FOLIO_TARGET } else { 'U:\FolioBuild\target' }
New-Item -ItemType Directory -Force -Path build | Out-Null
Set-Location rust
$ErrorActionPreference = 'Continue'
cargo build --release --locked 2>&1 | ForEach-Object { "$_" }
if ($LASTEXITCODE) { throw "Build failed" }
Copy-Item "$env:CARGO_TARGET_DIR/release/folio-studio.exe" "../build/Folio Canvas.exe" -Force
