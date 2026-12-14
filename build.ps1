param([switch]$Package)
$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
New-Item -ItemType Directory -Force -Path build/classes,build/input,build/tmp | Out-Null
$env:TEMP=$env:TMP=(Resolve-Path build/tmp).Path
javac -encoding UTF-8 -d build/classes Board.java
if ($LASTEXITCODE) { throw "Compile failed" }
java -cp build/classes Board --test
if ($LASTEXITCODE) { throw "Tests failed" }
if ($Package) {
 jar --create --file build/input/folio.jar --main-class Board -C build/classes .
 if ($LASTEXITCODE) { throw "Jar failed" }
 $out="build/"+(Get-Date -Format yyyyMMdd-HHmmss)
 jpackage --type app-image --name Folio --input build/input --main-jar folio.jar --dest $out --add-modules java.desktop,java.logging,java.net.http,jdk.crypto.ec
 if ($LASTEXITCODE) { throw "Packaging failed" }
 Set-Content -Encoding ascii -Path 'Launch.cmd' -Value ('@start "" "%~dp0'+$out+'\Folio\Folio.exe"')
 Write-Output "$out/Folio/Folio.exe"
}
