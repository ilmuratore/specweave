param(
  [Parameter(Mandatory)][string]$DatabasePath,
  [string]$ExecutablePath=(Join-Path $PSScriptRoot '..\target\release\specweave.exe')
)
$ErrorActionPreference='Stop'
if($PSVersionTable.PSVersion -lt [Version]'7.4'){throw 'PowerShell 7.4 or newer is required.'}
$db=(Resolve-Path -LiteralPath $DatabasePath).Path
$exe=(Resolve-Path -LiteralPath $ExecutablePath).Path
$output=& $exe --database $db studio-verify --json
if($LASTEXITCODE -ne 0){throw "Database verification command failed ($LASTEXITCODE)."}
$result=$output -join "`n" | ConvertFrom-Json
if($result.integrity_check -ne 'ok'){throw "SQLite integrity check failed: $($result.integrity_check)"}
if($result.foreign_key_violations -ne 0){throw "Foreign key violations: $($result.foreign_key_violations)"}
$result|ConvertTo-Json -Depth 8
