# Runs cargo with this machine's local toolchain. Usage: ./rust/cargo.ps1 test --release --locked
# Set FOLIO_TARGET to use a separate target directory (parallel worktrees must not share one).
$ErrorActionPreference = 'Continue'
$env:CARGO_HOME = "U:\FolioBuild\cargo"
$env:RUSTUP_HOME = "U:\FolioBuild\rustup"
$env:TEMP = $env:TMP = "U:\FolioBuild"
$env:Path = "U:\FolioToolchain\mingw64\bin;$env:CARGO_HOME\bin;$env:Path"
$env:CARGO_TARGET_DIR = if ($env:FOLIO_TARGET) { $env:FOLIO_TARGET } else { 'U:\FolioBuild\target' }
Set-Location $PSScriptRoot
& cargo @args 2>&1 | ForEach-Object { "$_" }
exit $LASTEXITCODE
