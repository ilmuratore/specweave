param(
    [Parameter(Mandatory = $true)]
    [string] $LegacyCatalogPath,
    [Parameter(Mandatory = $true)]
    [string] $CatalogRegistryPath,
    [switch] $Apply
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$legacy = [IO.Path]::GetFullPath($LegacyCatalogPath)
$destination = [IO.Path]::GetFullPath($CatalogRegistryPath)
if (-not (Test-Path -LiteralPath $legacy -PathType Leaf)) { throw "Legacy registry file not found: $legacy" }
if ([string]::Equals($legacy, $destination, [StringComparison]::OrdinalIgnoreCase)) { throw 'Legacy and destination paths must be different.' }

$bytes = [IO.File]::ReadAllBytes($legacy)
$beforeHash = (Get-FileHash -LiteralPath $legacy -Algorithm SHA256).Hash.ToLowerInvariant()
try { $json = [Text.Encoding]::UTF8.GetString($bytes) | ConvertFrom-Json -AsHashtable } catch { throw "Legacy JSON is invalid; preserved unchanged: $($_.Exception.Message)" }
if ($null -eq $json -or -not ($json.ContainsKey('catalogs') -and $json.ContainsKey('reports'))) {
    throw 'The file does not match the catalog registry schema. No changes were made.'
}
if (Test-Path -LiteralPath $destination) { throw "Destination already exists; refusing overwrite: $destination" }

$backup = "$legacy.pre-separation-$((Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssZ')).bak"
Write-Output "Classification: catalog-registry JSON; schema_version=$($json.schema_version); catalogs=$($json.catalogs.Count); candidates=$($json.candidates.Count); reports=$($json.reports.Count)"
Write-Output "Legacy path (preserved): $legacy"
Write-Output "Catalog destination: $destination"
Write-Output "Backup path: $backup"
Write-Output "Source SHA256: $beforeHash"
if (-not $Apply) { Write-Output 'DRY RUN: no files changed. Re-run with -Apply to copy only after reviewing the paths.'; exit 0 }

$parent = Split-Path -Parent $destination
New-Item -ItemType Directory -Force -Path $parent | Out-Null
Copy-Item -LiteralPath $legacy -Destination $backup
if ((Get-FileHash -LiteralPath $backup -Algorithm SHA256).Hash.ToLowerInvariant() -ne $beforeHash) {
    Remove-Item -LiteralPath $backup -Force
    throw 'Backup SHA256 mismatch; destination not created.'
}
Copy-Item -LiteralPath $legacy -Destination $destination
$copiedHash = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash.ToLowerInvariant()
if ($copiedHash -ne $beforeHash) {
    Remove-Item -LiteralPath $destination -Force
    throw 'Catalog copy SHA256 mismatch; legacy file and verified backup remain.'
}
$copied = [IO.File]::ReadAllText($destination, [Text.Encoding]::UTF8) | ConvertFrom-Json -AsHashtable
if (-not ($copied.ContainsKey('catalogs') -and $copied.ContainsKey('reports'))) {
    Remove-Item -LiteralPath $destination -Force
    throw 'Copied catalog registry failed schema validation; source and backup remain.'
}
if ((Get-FileHash -LiteralPath $legacy -Algorithm SHA256).Hash.ToLowerInvariant() -ne $beforeHash) {
    throw 'Legacy source changed during repair; destination retained for manual review.'
}
Write-Output "PASS: copied catalog registry validated. Legacy SHA256 remains $beforeHash; copied SHA256 is $copiedHash. The source registry should use a separate official-source-registry.json path."
