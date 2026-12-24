# Downloads PDFium, used by the documentation engine, into target\pdfium\ for
# `cargo run` and the tests. The version must match the pdfium-render feature
# in Cargo.toml (pdfium_7543).
Param(
    [Parameter()][string]$Destination
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$version = "7543"
$package = "pdfium-win-x64.tgz"
$sha256 = "0b08b606792a6cc593426efdefc6622611bce446d9e0270743846956ea1554ca"

$workspace = (Resolve-Path "$PSScriptRoot/..").Path
if (-not $Destination) {
    $Destination = "$workspace\target\pdfium"
}
$work = Join-Path ([System.IO.Path]::GetTempPath()) ([System.Guid]::NewGuid())
New-Item -Path $work -ItemType Directory -Force | Out-Null
try {
    $archive = "$work\$package"
    Invoke-WebRequest -Uri "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F$version/$package" -OutFile $archive
    if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne $sha256) {
        throw "PDFium package checksum mismatch"
    }
    tar -xzf $archive -C $work bin/pdfium.dll LICENSE licenses
    if (Test-Path $Destination) {
        Remove-Item -Path $Destination -Recurse -Force
    }
    New-Item -Path "$Destination\licenses" -ItemType Directory -Force | Out-Null
    Copy-Item -Path "$work\bin\pdfium.dll" -Destination $Destination
    Copy-Item -Path "$work\LICENSE" -Destination "$Destination\licenses\pdfium-binaries.txt"
    Copy-Item -Path "$work\licenses\*" -Destination "$Destination\licenses"
    Write-Output "PDFium chromium/$version in $Destination"
} finally {
    Remove-Item -Path $work -Recurse -Force
}
