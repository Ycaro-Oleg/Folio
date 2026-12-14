$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot/..
if(!(Test-Path U:\FolioBuild)){New-Item -ItemType Junction -Path U:\FolioBuild -Target "$PWD\build\rust" | Out-Null}; $env:CARGO_HOME="U:\FolioBuild\cargo"; $env:RUSTUP_HOME="U:\FolioBuild\rustup"; $env:TEMP=$env:TMP="U:\FolioBuild"; $env:Path="U:\FolioToolchain\mingw64\bin;$env:CARGO_HOME\bin;$env:Path"; Set-Location rust; $env:CARGO_TARGET_DIR='U:\FolioBuild\target'; 
cargo build --release --locked
if($LASTEXITCODE){throw "Build failed"}
Copy-Item "$env:CARGO_TARGET_DIR/release/folio-studio.exe" "../build/Folio Workspace.exe" -Force


