[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Get-CargoConfigPaths {
    param([string]$RepositoryRoot)

    $paths = [System.Collections.Generic.List[string]]::new()
    $current = [System.IO.DirectoryInfo]::new($RepositoryRoot)
    while ($null -ne $current) {
        foreach ($name in @('config.toml', 'config')) {
            $candidate = Join-Path (Join-Path $current.FullName '.cargo') $name
            if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                $paths.Add((Resolve-Path -LiteralPath $candidate).Path)
            }
        }
        $current = $current.Parent
    }

    $cargoHome = [Environment]::GetEnvironmentVariable('CARGO_HOME', 'Process')
    if ([string]::IsNullOrWhiteSpace($cargoHome)) {
        $cargoHome = Join-Path ([Environment]::GetFolderPath('UserProfile')) '.cargo'
    }
    foreach ($name in @('config.toml', 'config')) {
        $candidate = Join-Path $cargoHome $name
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            $resolved = (Resolve-Path -LiteralPath $candidate).Path
            if (-not $paths.Contains($resolved)) { $paths.Add($resolved) }
        }
    }
    return ,$paths.ToArray()
}

function Remove-CargoSection {
    param([string]$Text, [string]$SectionName)

    $escaped = [regex]::Escape($SectionName)
    $pattern = "(?ms)^\[$escaped\][ \t]*\r?\n.*?(?=^\[|\z)"
    return [regex]::Replace($Text, $pattern, '')
}

function Set-NetOfflineFalse {
    param([string]$Text)

    $lines = [System.Collections.Generic.List[string]]::new()
    $section = ''
    $netSectionFound = $false
    $offlineWritten = $false
    foreach ($line in ($Text -split "`r?`n")) {
        if ($line -match '^\s*\[([^]]+)\]\s*(?:#.*)?$') {
            if ($section -eq 'net' -and -not $offlineWritten) {
                $lines.Add('offline = false')
                $offlineWritten = $true
            }
            $section = $Matches[1].Trim()
            if ($section -eq 'net') { $netSectionFound = $true }
        }
        if ($section -eq 'net' -and $line -match '^\s*offline\s*=') {
            if (-not $offlineWritten) {
                $lines.Add('offline = false')
                $offlineWritten = $true
            }
            continue
        }
        $lines.Add($line)
    }
    if ($section -eq 'net' -and -not $offlineWritten) {
        $lines.Add('offline = false')
        $offlineWritten = $true
    }
    $result = ($lines -join "`n").TrimEnd()
    if (-not $netSectionFound) {
        if ($result.Length -gt 0) { $result += "`n`n" }
        $result += "[net]`noffline = false"
    }
    return $result + "`n"
}

function Invoke-CargoChecked {
    param([string[]]$Arguments, [string]$Description)

    & cargo @Arguments
    $exitCode = $LASTEXITCODE
    if ($exitCode -ne 0) { throw "$Description failed with exit code $exitCode" }
}

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Push-Location -LiteralPath $repoRoot
$cargoToml = Join-Path $repoRoot 'crates/studio-terminal/Cargo.toml'
$lockPath = Join-Path $repoRoot 'Cargo.lock'
$configPath = Join-Path $repoRoot '.cargo/config.toml'
$bootstrapBase = Join-Path $repoRoot '.dependency-bootstrap/a5-r1-terminal'
$attemptId = '{0}-{1}' -f [DateTime]::UtcNow.ToString('yyyyMMddTHHmmssfffZ'), ([guid]::NewGuid().ToString('N').Substring(0, 8))
$bootstrapRoot = Join-Path $bootstrapBase "attempt-$attemptId"
$vendorPath = Join-Path $repoRoot '.vendor-a5-r1'
$candidateVendor = Join-Path $bootstrapRoot 'vendor-candidate'
$isolatedCargoHome = Join-Path $bootstrapRoot 'cargo-home'
$manifestBackup = Join-Path $bootstrapRoot 'studio-terminal.Cargo.toml.before'
$lockBackup = Join-Path $bootstrapRoot 'Cargo.lock.before'
$configBackup = Join-Path $bootstrapRoot 'config.toml.before'
$onlineConfig = Join-Path $bootstrapRoot 'config.toml.online'
$configTemp = Join-Path $bootstrapRoot 'config.toml.new'
$errorRecord = Join-Path $bootstrapRoot 'failure.txt'
$oldCargoHome = [Environment]::GetEnvironmentVariable('CARGO_HOME', 'Process')
$oldOffline = [Environment]::GetEnvironmentVariable('CARGO_NET_OFFLINE', 'Process')
$oldSourceReplacement = [Environment]::GetEnvironmentVariable('CARGO_SOURCE_CRATES_IO_REPLACE_WITH', 'Process')
$oldRegistryIndex = [Environment]::GetEnvironmentVariable('CARGO_REGISTRIES_CRATES_IO_INDEX', 'Process')
$oldCargoHomeWasSet = $null -ne $oldCargoHome
$oldOfflineWasSet = $null -ne $oldOffline
$oldSourceReplacementWasSet = $null -ne $oldSourceReplacement
$oldRegistryIndexWasSet = $null -ne $oldRegistryIndex
$configWasChanged = $false
$vendorWasInstalled = $false

try {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { throw 'Cargo was not found on PATH.' }
    if (Test-Path -LiteralPath $vendorPath) { throw "Target vendor already exists: $vendorPath. Nothing was overwritten." }
    if (-not (Test-Path -LiteralPath $configPath -PathType Leaf)) { throw 'Local .cargo/config.toml is missing; refusing to alter Cargo source configuration.' }
    if (-not (Test-Path -LiteralPath $cargoToml -PathType Leaf) -or -not (Test-Path -LiteralPath $lockPath -PathType Leaf)) {
        throw 'The terminal manifest or workspace Cargo.lock is missing.'
    }

    $cargoConfigs = @(Get-CargoConfigPaths -RepositoryRoot $repoRoot)
    $externalConfigs = @($cargoConfigs | Where-Object { $_ -ne (Resolve-Path -LiteralPath $configPath).Path })
    $inheritedOverrides = [System.Collections.Generic.List[string]]::new()
    foreach ($path in $externalConfigs) {
        $text = Get-Content -Raw -Encoding UTF8 -LiteralPath $path
        if ($text -match '(?m)^\s*replace-with\s*=') { $inheritedOverrides.Add("source replacement in $path") }
        if ($text -match '(?m)^\s*offline\s*=\s*true\b') { $inheritedOverrides.Add("offline mode in $path") }
    }
    if ($inheritedOverrides.Count -gt 0) {
        throw "Inherited Cargo configuration would override online resolution: $($inheritedOverrides -join '; '). Resolve it explicitly before retrying. No files have been changed."
    }

    $originalConfig = Get-Content -Raw -Encoding UTF8 -LiteralPath $configPath
    if ($originalConfig -notmatch '(?ms)^\[source\.crates-io\]\s*replace-with\s*=\s*"(?<replacement>[^"]+)"') {
        throw 'Expected crates.io source replacement was not found in the repository Cargo configuration.'
    }
    $replacementName = $Matches.replacement
    $sourceSection = "source.$replacementName"
    $replacementSectionPattern = "(?ms)^\[$([regex]::Escape($sourceSection))\]\s*directory\s*=\s*""(?<directory>[^""]+)"""
    if ($originalConfig -notmatch $replacementSectionPattern) {
        throw "The configured vendor source section [$sourceSection] is missing or has an unsupported form."
    }
    $oldVendorPath = Join-Path $repoRoot $Matches.directory
    if (-not (Test-Path -LiteralPath $oldVendorPath -PathType Container)) {
        throw "The existing vendor is missing: $oldVendorPath"
    }

    $envOffline = [Environment]::GetEnvironmentVariable('CARGO_NET_OFFLINE', 'Process')
    $envReplacement = [Environment]::GetEnvironmentVariable('CARGO_SOURCE_CRATES_IO_REPLACE_WITH', 'Process')
    $envRegistryIndex = [Environment]::GetEnvironmentVariable('CARGO_REGISTRIES_CRATES_IO_INDEX', 'Process')
    Write-Host "Active workspace source replacement: crates.io -> $replacementName ($oldVendorPath)"
    Write-Host "CARGO_NET_OFFLINE before bootstrap: $(if ([string]::IsNullOrEmpty($envOffline)) { '<unset>' } else { $envOffline })"
    Write-Host "CARGO_SOURCE_CRATES_IO_REPLACE_WITH: $(if ([string]::IsNullOrEmpty($envReplacement)) { '<unset>' } else { '<set; temporarily cleared>' })"
    Write-Host "CARGO_REGISTRIES_CRATES_IO_INDEX: $(if ([string]::IsNullOrEmpty($envRegistryIndex)) { '<unset; default crates.io>' } else { '<set; temporarily cleared>' })"
    Write-Host "Other inherited Cargo configs checked: $($externalConfigs.Count); no offline=true or source replacement found."

    New-Item -ItemType Directory -Path $bootstrapRoot -Force | Out-Null
    Copy-Item -LiteralPath $cargoToml -Destination $manifestBackup
    Copy-Item -LiteralPath $lockPath -Destination $lockBackup
    Copy-Item -LiteralPath $configPath -Destination $configBackup

    # Resolve crates.io online without the workspace vendor replacement. Isolate CARGO_HOME
    # so user-level configuration and cache cannot silently re-enable a source replacement.
    $onlineText = Remove-CargoSection -Text $originalConfig -SectionName 'source.crates-io'
    $onlineText = Remove-CargoSection -Text $onlineText -SectionName $sourceSection
    $onlineText = Set-NetOfflineFalse -Text $onlineText
    Set-Content -LiteralPath $onlineConfig -Value $onlineText -Encoding UTF8
    Set-Content -LiteralPath $configTemp -Value $onlineText -Encoding UTF8
    Move-Item -LiteralPath $configTemp -Destination $configPath -Force
    $configWasChanged = $true
    New-Item -ItemType Directory -Path $isolatedCargoHome | Out-Null
    [Environment]::SetEnvironmentVariable('CARGO_HOME', $isolatedCargoHome, 'Process')
    [Environment]::SetEnvironmentVariable('CARGO_NET_OFFLINE', 'false', 'Process')
    [Environment]::SetEnvironmentVariable('CARGO_SOURCE_CRATES_IO_REPLACE_WITH', $null, 'Process')
    [Environment]::SetEnvironmentVariable('CARGO_REGISTRIES_CRATES_IO_INDEX', $null, 'Process')

    Invoke-CargoChecked -Arguments @('add', '--package', 'studio-terminal', 'portable-pty@=0.9.0') -Description 'cargo add portable-pty'
    Invoke-CargoChecked -Arguments @('add', '--package', 'studio-terminal', 'vt100@=0.18.1') -Description 'cargo add vt100'
    Invoke-CargoChecked -Arguments @('check', '--workspace') -Description 'cargo check --workspace'

    Invoke-CargoChecked -Arguments @('vendor', '--locked', '--versioned-dirs', $candidateVendor) -Description 'cargo vendor'
    if (-not (Test-Path -LiteralPath $candidateVendor -PathType Container)) {
        throw 'cargo vendor reported success but the candidate directory is absent.'
    }

    Move-Item -LiteralPath $candidateVendor -Destination $vendorPath
    $vendorWasInstalled = $true
    $finalConfig = [regex]::Replace(
        $originalConfig,
        '(?m)(^\s*directory\s*=\s*")[^"]+("\s*$)',
        ('$1' + '.vendor-a5-r1' + '$2'),
        1
    )
    if ($finalConfig -ceq $originalConfig) { throw 'Could not prepare the final vendored Cargo configuration.' }
    Set-Content -LiteralPath $configTemp -Value $finalConfig -Encoding UTF8
    Move-Item -LiteralPath $configTemp -Destination $configPath -Force

    Invoke-CargoChecked -Arguments @('test', '--offline', '--locked', '--workspace') -Description 'offline locked workspace tests'
    Write-Host "Terminal dependencies vendored and verified. Previous vendor preserved: $oldVendorPath; active vendor: $vendorPath"
    Write-Host "Bootstrap backups retained at: $bootstrapRoot"
}
catch {
    $failureMessage = $_.Exception.Message
    try {
        if (Test-Path -LiteralPath $manifestBackup -PathType Leaf) {
            Copy-Item -LiteralPath $manifestBackup -Destination $cargoToml -Force
        }
        if (Test-Path -LiteralPath $lockBackup -PathType Leaf) {
            Copy-Item -LiteralPath $lockBackup -Destination $lockPath -Force
        }
        if ($configWasChanged -and (Test-Path -LiteralPath $configBackup -PathType Leaf)) {
            Copy-Item -LiteralPath $configBackup -Destination $configPath -Force
        }
        if ($vendorWasInstalled -and (Test-Path -LiteralPath $vendorPath -PathType Container)) {
            Remove-Item -LiteralPath $vendorPath -Recurse -Force
        }
        if (Test-Path -LiteralPath $bootstrapRoot -PathType Container) {
            Set-Content -LiteralPath $errorRecord -Value $failureMessage -Encoding UTF8
        }
    }
    catch {
        $failureMessage += "`nRollback error: $($_.Exception.Message). Backups remain in $bootstrapRoot"
    }
    Write-Warning "Terminal dependency bootstrap failed; rollback attempted. $failureMessage"
    if (Test-Path -LiteralPath $bootstrapRoot -PathType Container) {
        Write-Warning "Preserved rollback checkpoint: $bootstrapRoot"
    }
    throw $failureMessage
}
finally {
    if ($oldCargoHomeWasSet) {
        [Environment]::SetEnvironmentVariable('CARGO_HOME', $oldCargoHome, 'Process')
    } else {
        [Environment]::SetEnvironmentVariable('CARGO_HOME', $null, 'Process')
    }
    if ($oldOfflineWasSet) {
        [Environment]::SetEnvironmentVariable('CARGO_NET_OFFLINE', $oldOffline, 'Process')
    } else {
        [Environment]::SetEnvironmentVariable('CARGO_NET_OFFLINE', $null, 'Process')
    }
    if ($oldSourceReplacementWasSet) {
        [Environment]::SetEnvironmentVariable('CARGO_SOURCE_CRATES_IO_REPLACE_WITH', $oldSourceReplacement, 'Process')
    } else {
        [Environment]::SetEnvironmentVariable('CARGO_SOURCE_CRATES_IO_REPLACE_WITH', $null, 'Process')
    }
    if ($oldRegistryIndexWasSet) {
        [Environment]::SetEnvironmentVariable('CARGO_REGISTRIES_CRATES_IO_INDEX', $oldRegistryIndex, 'Process')
    } else {
        [Environment]::SetEnvironmentVariable('CARGO_REGISTRIES_CRATES_IO_INDEX', $null, 'Process')
    }
    Pop-Location
}
