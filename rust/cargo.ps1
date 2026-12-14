# Runs any cargo command for Folio from the rust folder. Usage: ./rust/cargo.ps1 test --release --locked
# Toolchain and target directory come from toolchain.ps1: the portable toolchain in U:\FolioBuild
# when it exists, otherwise cargo from PATH. Set FOLIO_TARGET for a separate target directory.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\toolchain.ps1"
$ErrorActionPreference = 'Continue'
Set-Location $PSScriptRoot
& cargo @args 2>&1 | ForEach-Object { "$_" }
exit $LASTEXITCODE
