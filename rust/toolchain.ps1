# Shared by cargo.ps1, build.ps1 and release.ps1 (dot-sourced): picks the Rust toolchain and
# the cargo target directory.
#
# - The maintainer's machine keeps a portable toolchain in U:\FolioBuild (rustup, cargo and a
#   WinLibs MinGW in U:\FolioToolchain). It is used when present.
# - Everywhere else cargo comes from PATH: a stock rustup install with the stable MSVC or GNU
#   toolchain. Set FOLIO_PORTABLE=0 to force this even when U:\FolioBuild exists.
# - FOLIO_TARGET overrides the target directory (default: U:\FolioBuild\target with the portable
#   toolchain, rust\target otherwise). Parallel worktrees must each use their own.
$repo = Split-Path $PSScriptRoot
if ($env:FOLIO_PORTABLE -ne '0' -and (Test-Path 'U:\') -and !(Test-Path 'U:\FolioBuild') -and (Test-Path "$repo\build\rust\cargo\bin\cargo.exe")) {
    # The portable toolchain lives in the main checkout's build\rust; U:\FolioBuild is a short alias.
    New-Item -ItemType Junction -Path 'U:\FolioBuild' -Target "$repo\build\rust" | Out-Null
}
if ($env:FOLIO_PORTABLE -ne '0' -and (Test-Path 'U:\FolioBuild\cargo\bin\cargo.exe')) {
    $env:CARGO_HOME = 'U:\FolioBuild\cargo'
    $env:RUSTUP_HOME = 'U:\FolioBuild\rustup'
    $env:TEMP = $env:TMP = 'U:\FolioBuild'
    $env:Path = "U:\FolioToolchain\mingw64\bin;$env:CARGO_HOME\bin;$env:Path"
    $defaultTarget = 'U:\FolioBuild\target'
} else {
    $defaultTarget = Join-Path $PSScriptRoot 'target'
}
$env:CARGO_TARGET_DIR = if ($env:FOLIO_TARGET) { $env:FOLIO_TARGET } else { $defaultTarget }
if (!(Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw 'cargo was not found. Install Rust with rustup (https://rustup.rs), stable MSVC or GNU toolchain, then open a new terminal.'
}
