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
    throw
} finally {
    foreach ($temporary in $stagedPaths.Values) {
        if (Test-Path -LiteralPath $temporary) { Remove-Item -LiteralPath $temporary }
    }
    $manifestTemporary = Join-Path $destination 'install-manifest.json.new'
    if (Test-Path -LiteralPath $manifestTemporary) { Remove-Item -LiteralPath $manifestTemporary }
}
