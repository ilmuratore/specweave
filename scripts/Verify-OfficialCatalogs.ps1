param(
    [Parameter(Mandatory)] [string] $SpecWeaveExe,
    [Parameter(Mandatory)] [string] $Database,
    [Parameter(Mandatory)] [string] $RegistryPath,
    [Parameter(Mandatory)] [string] $ReportDirectory
)

$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $SpecWeaveExe).Path
$db = (Resolve-Path -LiteralPath $Database).Path
$registryDirectory = Split-Path -Parent $RegistryPath
New-Item -ItemType Directory -Force -Path $registryDirectory, $ReportDirectory | Out-Null

$catalogJson = & $exe catalogs --registry $RegistryPath
if ($LASTEXITCODE -ne 0) { throw "Catalog listing failed with exit code $LASTEXITCODE" }
$catalogs = ($catalogJson -join "`n") | ConvertFrom-Json
$results = foreach ($catalog in $catalogs | Where-Object enabled) {
    $resultPath = Join-Path $ReportDirectory ($catalog.id + '.json')
    $output = & $exe --database $db discover-catalog --registry $RegistryPath $catalog.id
    $exitCode = $LASTEXITCODE
    if ($exitCode -eq 0) {
        $output | Set-Content -LiteralPath $resultPath -Encoding utf8
        $result = Get-Content -LiteralPath $resultPath -Raw -Encoding utf8 | ConvertFrom-Json
        [pscustomobject]@{ catalog_id = $catalog.id; status = $result.status; candidates = $result.candidates; detail = $result.detail; report = $resultPath; exit_code = $exitCode }
    } else {
        [pscustomobject]@{ catalog_id = $catalog.id; status = 'SOURCE_UNREACHABLE'; candidates = 0; detail = "CLI exit code $exitCode"; report = $null; exit_code = $exitCode }
    }
}
$summaryPath = Join-Path $ReportDirectory 'official-catalog-check.json'
$results | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $summaryPath -Encoding utf8
Write-Host "Catalog checks completed. No documents were downloaded. Database was opened read-only. Summary: $summaryPath"
Write-Host "Review each result: an empty or successful discovery does not prove complete coverage, current revisions, license, or authenticity."
