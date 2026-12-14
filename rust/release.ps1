# Builds Folio for release and packages it:
#   dist\Folio-<version>\Folio.exe, README.txt, LICENSE-THIRD-PARTY.txt
#   dist\Folio-<version>.zip and dist\Folio-<version>.zip.sha256
# The version comes from rust/Cargo.toml. Usage, from any folder:
#   powershell -NoProfile -ExecutionPolicy Bypass -File rust\release.ps1
# Toolchain selection is shared with build.ps1 (see toolchain.ps1). The release build uses its own
# target directory (<target>-dist) because it remaps local folder names out of the binary.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\toolchain.ps1"
$version = (Select-String -Path "$PSScriptRoot\Cargo.toml" -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$name = "Folio-$version"
$dist = Join-Path $repo 'dist'
$stage = Join-Path $dist $name
$env:CARGO_TARGET_DIR = "$env:CARGO_TARGET_DIR-dist"

# Panic messages embed source paths. Map the cargo registry, the target folder (generated
# bindings) and this checkout to neutral names, and set FOLIO_RELEASE so build.rs leaves the
# checkout path out of terminal::root. CARGO_ENCODED_RUSTFLAGS allows spaces in the paths.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$env:CARGO_ENCODED_RUSTFLAGS = @(
    "--remap-path-prefix=$cargoHome=cargo"
    "--remap-path-prefix=$env:CARGO_TARGET_DIR=target"
    "--remap-path-prefix=$repo=folio"
) -join [char]0x1f
$env:FOLIO_RELEASE = '1'

Set-Location $PSScriptRoot
$ErrorActionPreference = 'Continue'
cargo build --release --locked 2>&1 | ForEach-Object { "$_" }
if ($LASTEXITCODE) { throw 'Release build failed' }
# Third-party notices: every crate linked into the exe with its declared license.
$crates = cargo tree --locked -e normal --prefix none --format '{p}|{l}' 2>$null |
    ForEach-Object { ($_ -replace ' \(\*\)$', '').Trim() } |
    Where-Object { $_ -and $_ -notmatch '^folio-studio ' } |
    Sort-Object -Unique
if ($LASTEXITCODE -or !$crates) { throw 'cargo tree failed' }
$ErrorActionPreference = 'Stop'

$exe = "$env:CARGO_TARGET_DIR\release\folio-studio.exe"
# Refuse to package an exe that still names a local folder: the checkout, target, cargo or home.
$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe))
$private = @($repo, $env:CARGO_TARGET_DIR, $cargoHome, $env:USERPROFILE) |
    Where-Object { $_ -and $_.Length -ge 4 } |
    ForEach-Object { $_; $_.Replace('\', '/') } |
    Where-Object { $text.IndexOf($_, [StringComparison]::OrdinalIgnoreCase) -ge 0 }
if ($private) { throw "Folio.exe still contains local paths: $($private -join ', ')" }

if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item $exe "$stage\Folio.exe"
(Get-Content -Raw "$repo\docs\release\README.txt").Replace('{version}', $version) |
    Set-Content -Encoding utf8 "$stage\README.txt"
$table = $crates | ForEach-Object {
    $crate, $license = $_ -split '\|', 2
    if (!$license) { $license = 'see the crate source' }
    '  {0,-48} {1}' -f $crate, $license
}
$notice = @(
    "Folio $version includes third-party software. Their licenses follow."
    ''
    '== Lucide icons (rust/assets/lucide.ttf) =='
    ''
    (Get-Content -Raw "$PSScriptRoot\assets\LUCIDE-LICENSE").TrimEnd()
    ''
    '== Rust crates compiled into Folio.exe =='
    ''
    'Each crate is distributed under the license named here. The full license texts ship with'
    'each crate''s source on https://crates.io.'
    ''
) + $table
$notice | Set-Content -Encoding utf8 "$stage\LICENSE-THIRD-PARTY.txt"

$zip = Join-Path $dist "$name.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $stage -DestinationPath $zip
$hash = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
"$hash  $name.zip" | Set-Content -Encoding ascii "$zip.sha256"
"{0} ({1:N1} MB)" -f $zip, ((Get-Item $zip).Length / 1MB)
"sha256 $hash"
