param([Parameter(Mandatory)][string]$InstallRoot)
$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSVersion -lt [Version]'5.1') { throw 'PowerShell 5.1 or newer is required.' }

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$destination = [IO.Path]::GetFullPath($InstallRoot)
if (Test-Path -LiteralPath $destination) {
    $destination = (Resolve-Path -LiteralPath $destination).Path
} else {
    New-Item -ItemType Directory -Path $destination | Out-Null
}

foreach ($directory in @(
    'resources', 'extensions', 'config', 'data/library', 'data/database',
    'data/downloads', 'data/cache', 'data/backups', 'data/logs',
    'data/reports', 'data/quarantine'
)) {
    New-Item -ItemType Directory -Force -Path (Join-Path $destination $directory) | Out-Null
}

Push-Location $root
try {
    cargo --offline --locked build --workspace --release
    if ($LASTEXITCODE -ne 0) { throw "Release build failed ($LASTEXITCODE)" }
} finally {
    Pop-Location
}

$binaries = @(
    [pscustomobject]@{ Name = 'specweave.exe'; Source = (Join-Path $root 'target/release/specweave.exe'); Smoke = @('--help') },
    [pscustomobject]@{ Name = 'specweave-studio.exe'; Source = (Join-Path $root 'target/release/specweave-studio.exe'); Smoke = @('--version') }
)
$pdfiumSourceRoot = Join-Path $root '.dependency-bootstrap/pdfium-8179-runtime'
$pdfiumSource = Join-Path $pdfiumSourceRoot 'bin/pdfium.dll'
if (!(Test-Path -LiteralPath $pdfiumSource -PathType Leaf)) { throw "Verified PDFium runtime is missing: $pdfiumSource" }
$pdfiumHash = (Get-FileHash -LiteralPath $pdfiumSource -Algorithm SHA256).Hash.ToLowerInvariant()
if ($pdfiumHash -ne 'b9324fe77556753e24443b8ff1d03b39a3aa01ccd6e56e7debb82922438e8965') { throw 'PDFium runtime SHA256 does not match the locally verified release artifact.' }
$pdfiumTargetRoot = Join-Path $destination 'resources/pdfium'
$pdfiumTarget = Join-Path $pdfiumTargetRoot 'pdfium.dll'
$pdfiumStage = Join-Path $destination ('pdfium.dll.new-' + [Guid]::NewGuid().ToString('N'))
Copy-Item -LiteralPath $pdfiumSource -Destination $pdfiumStage
if ((Get-FileHash -LiteralPath $pdfiumStage -Algorithm SHA256).Hash.ToLowerInvariant() -ne $pdfiumHash) { Remove-Item -LiteralPath $pdfiumStage; throw 'Staged PDFium runtime SHA256 mismatch.' }
$pdfiumLicense = Join-Path $pdfiumSourceRoot 'LICENSE'
$pdfiumVersion = Join-Path $pdfiumSourceRoot 'VERSION'
$pdfiumLicenses = Join-Path $pdfiumSourceRoot 'licenses'
foreach ($required in @($pdfiumLicense, $pdfiumVersion, $pdfiumLicenses)) { if (!(Test-Path -LiteralPath $required)) { Remove-Item -LiteralPath $pdfiumStage -ErrorAction SilentlyContinue; throw "PDFium notice/runtime component missing: $required" } }
foreach ($binary in $binaries) {
    if (!(Test-Path -LiteralPath $binary.Source -PathType Leaf)) {
        throw "Release artifact missing: $($binary.Source)"
    }
}

$rollback = Join-Path $destination 'rollback'
$backupPaths = @{}
$hadCurrent = @{}
$stagedPaths = @{}
$records = @()
$installedNames = @()
$pdfiumBackup = $null
$pdfiumInstalled = $false
try {
foreach ($binary in $binaries) {
    $current = Join-Path $destination $binary.Name
    $hadCurrent[$binary.Name] = Test-Path -LiteralPath $current -PathType Leaf
    $hash = (Get-FileHash -LiteralPath $binary.Source -Algorithm SHA256).Hash.ToLowerInvariant()
    $temporary = Join-Path $destination ($binary.Name + '.new-' + [Guid]::NewGuid().ToString('N'))
    Copy-Item -LiteralPath $binary.Source -Destination $temporary
    if ((Get-FileHash -LiteralPath $temporary -Algorithm SHA256).Hash.ToLowerInvariant() -ne $hash) {
        Remove-Item -LiteralPath $temporary
        throw "New binary hash verification failed: $($binary.Name)"
    }
    $stagedPaths[$binary.Name] = $temporary
    if (!$hadCurrent[$binary.Name]) { continue }
    New-Item -ItemType Directory -Force -Path $rollback | Out-Null
    $backup = Join-Path $rollback ((Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssZ') + '-' + $binary.Name)
    Copy-Item -LiteralPath $current -Destination $backup
    if ((Get-FileHash -LiteralPath $backup -Algorithm SHA256).Hash -ne (Get-FileHash -LiteralPath $current -Algorithm SHA256).Hash) {
        throw "Existing binary backup verification failed: $($binary.Name)"
    }
    $stream = $null
    try { $stream = [IO.File]::Open($current, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None) }
    catch { throw "Application binary is in use; deployment stopped: $($binary.Name)" }
    finally { if ($stream) { $stream.Dispose() } }
    $backupPaths[$binary.Name] = $backup
}
    foreach ($binary in $binaries) {
        $current = Join-Path $destination $binary.Name
        $hash = (Get-FileHash -LiteralPath $binary.Source -Algorithm SHA256).Hash.ToLowerInvariant()
        $temporary = $stagedPaths[$binary.Name]
        Move-Item -LiteralPath $temporary -Destination $current -Force
        $installedNames += $binary.Name
        $records += [pscustomobject]@{ binary = $binary.Name; sha256 = $hash }
    }

    New-Item -ItemType Directory -Force -Path $pdfiumTargetRoot | Out-Null
    if (Test-Path -LiteralPath $pdfiumTarget) {
        New-Item -ItemType Directory -Force -Path $rollback | Out-Null
        $pdfiumBackup = Join-Path $rollback ((Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssZ') + '-pdfium.dll')
        Copy-Item -LiteralPath $pdfiumTarget -Destination $pdfiumBackup
        if ((Get-FileHash -LiteralPath $pdfiumBackup -Algorithm SHA256).Hash -ne (Get-FileHash -LiteralPath $pdfiumTarget -Algorithm SHA256).Hash) { throw 'Existing PDFium rollback copy verification failed.' }
        $stream = $null
        try { $stream = [IO.File]::Open($pdfiumTarget, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None) }
        catch { throw 'PDFium is in use; deployment stopped.' }
        finally { if ($stream) { $stream.Dispose() } }
    }
    Move-Item -LiteralPath $pdfiumStage -Destination $pdfiumTarget -Force
    $pdfiumInstalled = $true
    Copy-Item -LiteralPath $pdfiumLicense -Destination (Join-Path $pdfiumTargetRoot 'LICENSE') -Force
    Copy-Item -LiteralPath $pdfiumVersion -Destination (Join-Path $pdfiumTargetRoot 'VERSION') -Force
    Copy-Item -LiteralPath $pdfiumLicenses -Destination $pdfiumTargetRoot -Recurse -Force

    foreach ($binary in $binaries) {
        $installed = Join-Path $destination $binary.Name
        & $installed @($binary.Smoke)
        if ($LASTEXITCODE -ne 0) {
            throw "Post-deployment smoke test failed for $($binary.Name) ($LASTEXITCODE)."
        }
    }

$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
$commit = 'unavailable'
try { $commit = (git -C $root rev-parse HEAD).Trim() } catch { }
$manifest = [pscustomobject]@{
    version = $version
    installed_utc = (Get-Date).ToUniversalTime().ToString('o')
    commit = $commit
    binaries = $records
    pdfium = [pscustomobject]@{
        version = '160.0.8179.0'
        release = 'https://github.com/bblanchon/pdfium-binaries/releases/tag/chromium/8179'
        sha256 = $pdfiumHash
        components = @('pdfium.dll', 'LICENSE', 'VERSION', 'licenses/')
        license = 'BSD-3-Clause and bundled third-party notices; see resources/pdfium/LICENSE and resources/pdfium/licenses/'
    }
    gui_available = $true
}
$manifestTemporary = Join-Path $destination 'install-manifest.json.new'
$manifest | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $manifestTemporary -Encoding utf8
Move-Item -LiteralPath $manifestTemporary -Destination (Join-Path $destination 'install-manifest.json') -Force
} catch {
    foreach ($name in $installedNames) {
        $current = Join-Path $destination $name
        if ($hadCurrent[$name]) {
            Copy-Item -LiteralPath $backupPaths[$name] -Destination $current -Force
        } elseif (Test-Path -LiteralPath $current) {
            Remove-Item -LiteralPath $current
        }
    }
    if ($pdfiumInstalled) {
        if ($pdfiumBackup) { Copy-Item -LiteralPath $pdfiumBackup -Destination $pdfiumTarget -Force }
        elseif (Test-Path -LiteralPath $pdfiumTarget) { Remove-Item -LiteralPath $pdfiumTarget }
    }
    throw
} finally {
    foreach ($temporary in $stagedPaths.Values) {
        if (Test-Path -LiteralPath $temporary) { Remove-Item -LiteralPath $temporary }
    }
    if (Test-Path -LiteralPath $pdfiumStage) { Remove-Item -LiteralPath $pdfiumStage }
    $manifestTemporary = Join-Path $destination 'install-manifest.json.new'
    if (Test-Path -LiteralPath $manifestTemporary) { Remove-Item -LiteralPath $manifestTemporary }
}
