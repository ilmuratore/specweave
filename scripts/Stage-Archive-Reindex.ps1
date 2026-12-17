param(
    [Parameter(Mandatory)] [string] $SpecWeaveExe,
    [Parameter(Mandatory)] [string] $ProductionDatabase,
    [Parameter(Mandatory)] [string[]] $ArchivePaths,
    [Parameter(Mandatory)] [string] $StageParent
)

$ErrorActionPreference = 'Stop'
function Get-FileSha256([string] $Path) {
    $stream = [IO.File]::OpenRead($Path)
    try {
        $sha = [Security.Cryptography.SHA256]::Create()
        try { return (($sha.ComputeHash($stream) | ForEach-Object { $_.ToString('x2') }) -join '') }
        finally { $sha.Dispose() }
    }
    finally { $stream.Dispose() }
}
$exe = (Resolve-Path -LiteralPath $SpecWeaveExe).Path
$productionDb = (Resolve-Path -LiteralPath $ProductionDatabase).Path
foreach ($archive in $ArchivePaths) {
    if (-not (Test-Path -LiteralPath $archive -PathType Leaf)) { throw "Archive does not exist: $archive" }
    if ([IO.Path]::GetExtension($archive) -ine '.zip') { throw "Not a ZIP file: $archive" }
}
New-Item -ItemType Directory -Force -Path $StageParent | Out-Null
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$stage = Join-Path (Resolve-Path -LiteralPath $StageParent).Path "archive-reindex-$stamp"
New-Item -ItemType Directory -Path $stage | Out-Null
$input = Join-Path $stage 'input'
New-Item -ItemType Directory -Path $input | Out-Null
$copied = @()
foreach ($archive in $ArchivePaths) {
    $source = (Resolve-Path -LiteralPath $archive).Path
    $name = [IO.Path]::GetFileName($source)
    $destination = Join-Path $input $name
    if (Test-Path -LiteralPath $destination) { throw "Archive filename collision: $name" }
    $before = Get-FileSha256 $source
    Copy-Item -LiteralPath $source -Destination $destination
    $after = Get-FileSha256 $destination
    if ($before -ne $after) { throw "Staged copy hash mismatch: $name" }
    $copied += [pscustomobject]@{ source = $source; staged = $destination; sha256 = $after; bytes = (Get-Item -LiteralPath $destination).Length }
}

$stageDb = Join-Path $stage 'staging.sqlite3'
$cache = Join-Path $stage 'scan-cache.json'
$indexReport = Join-Path $stage 'index-report.json'
$productionInventory = Join-Path $stage 'production-inventory.json'
$stagingInventory = Join-Path $stage 'staging-inventory.json'
$summary = Join-Path $stage 'comparison.json'

& $exe --database $productionDb inventory --json | Set-Content -LiteralPath $productionInventory -Encoding utf8
if ($LASTEXITCODE -ne 0) { throw "Production read-only inventory failed: $LASTEXITCODE" }
& $exe --database $stageDb init
if ($LASTEXITCODE -ne 0) { throw "Staging database initialization failed: $LASTEXITCODE" }
& $exe --database $stageDb index $input --library archive-reindex-stage --cache $cache --max-text-bytes 536870912 | Set-Content -LiteralPath $indexReport -Encoding utf8
if ($LASTEXITCODE -ne 0) { throw "Staging archive index failed: $LASTEXITCODE" }
& $exe --database $stageDb inventory --json | Set-Content -LiteralPath $stagingInventory -Encoding utf8
if ($LASTEXITCODE -ne 0) { throw "Staging inventory failed: $LASTEXITCODE" }
$old = Get-Content -LiteralPath $productionInventory -Raw -Encoding utf8 | ConvertFrom-Json
$new = Get-Content -LiteralPath $stagingInventory -Raw -Encoding utf8 | ConvertFrom-Json
$result = [pscustomobject]@{
    stage = $stage
    promotion_performed = $false
    production_database_modified = $false
    copied_archives = $copied
    production_inventory_summary = $old.summary
    staging_inventory_summary = $new.summary
    indexing_report = $indexReport
    parser_limits = 'The ZIP parser retains its configured safety ceilings; a partial archive result is not treated as complete.'
}
$result | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $summary -Encoding utf8
Write-Host "Staging reindex completed. No production promotion occurred. Review $summary and $indexReport before any manual decision."
