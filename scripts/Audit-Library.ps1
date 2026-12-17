param(
    [Parameter(Mandatory)] [string] $SpecWeaveExe,
    [Parameter(Mandatory)] [string] $LibraryRoot,
    [Parameter(Mandatory)] [string] $Database,
    [Parameter(Mandatory)] [string] $ReportPath,
    [Parameter(Mandatory)] [string] $CachePath
)

$ErrorActionPreference = 'Stop'
foreach ($path in @($SpecWeaveExe, $LibraryRoot, $Database)) {
    if (-not (Test-Path -LiteralPath $path)) { throw "Required path does not exist: $path" }
}
$exe = (Resolve-Path -LiteralPath $SpecWeaveExe).Path
$root = (Resolve-Path -LiteralPath $LibraryRoot).Path
$db = (Resolve-Path -LiteralPath $Database).Path
$reportDirectory = Split-Path -Parent $ReportPath
$cacheDirectory = Split-Path -Parent $CachePath
New-Item -ItemType Directory -Force -Path $reportDirectory, $cacheDirectory | Out-Null

& $exe --database $db audit-library $root --cache $CachePath | Set-Content -LiteralPath $ReportPath -Encoding utf8
if ($LASTEXITCODE -ne 0) { throw "audit-library failed with exit code $LASTEXITCODE" }
$parsed = Get-Content -LiteralPath $ReportPath -Raw -Encoding utf8 | ConvertFrom-Json
if ($parsed.root -ne $root) { throw 'Report root does not match the selected library root.' }
Write-Host "Read-only filesystem/database audit saved to $ReportPath"
Write-Host "Files=$($parsed.scanned_files) bytesHashed=$($parsed.bytes_hashed) duplicateGroups=$($parsed.duplicate_groups.Count) unsupported=$($parsed.unsupported_formats.Count) inputLimit=$($parsed.configured_input_limit_exceeded.Count) notIndexed=$($parsed.not_indexed_in_database.Count) archiveAlignmentUnknown=$($parsed.archive_alignment_unknown.Count)"
