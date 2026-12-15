param([string]$Root=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path)
$ErrorActionPreference='Stop'
if($PSVersionTable.PSVersion -lt [Version]'7.4'){throw 'PowerShell 7.4 or newer is required.'}
$root=(Resolve-Path -LiteralPath $Root).Path
$forbiddenNames='(?i)(\.sqlite3?$|\.db$|\.pdf$|\.zip$|\.7z$|\.rar$|\.xlsx?$|\.log$|\.pem$|\.key$|\.pfx$|\.p12$|\.env$|credentials|token|secret|manifest-private|source-inventory|a1-baseline)'
$candidatePaths=& git -C $root ls-files --cached --others --exclude-standard
if($LASTEXITCODE -ne 0){throw 'Unable to enumerate Git publication candidates.'}
$candidateFiles=@($candidatePaths | ForEach-Object { Join-Path $root $_ } | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf })
$matches=@($candidateFiles | Where-Object { $relative=$_.Substring($root.Length).TrimStart('\'); $_.Name -match $forbiddenNames -or $relative -match '(?i)^(data|library|downloads|backups|quarantine|reports)\\' })
if($matches){$matches|ForEach-Object { [pscustomobject]@{Path=$_.Substring($root.Length).TrimStart('\');Length=(Get-Item -LiteralPath $_).Length} }|Format-Table -AutoSize;throw 'Potentially private or proprietary Git publication candidates are present.'}
$privateSnapshotName=@('legacy-v03-snapshot','.sqlite3') -join ''
$personalPattern='(?i)([A-Z]:\\Users\\[^\\\s]+|'+[regex]::Escape($privateSnapshotName)+')'
$personalReferences=@($candidateFiles | Where-Object { $_ -match '(?i)\.(rs|md|toml|ps1|json|ya?ml|txt)$' } | Select-String -Pattern $personalPattern -List)
if($personalReferences){$personalReferences|Select-Object Path,LineNumber,Line|Format-Table -AutoSize;throw 'Machine-specific paths or private legacy snapshot references are present in publication candidates.'}
$required=@('README.md','AGENTS.md','CONTRIBUTING.md','SECURITY.md','CHANGELOG.md','ROADMAP.md','TRACKER.md','ARCHITECTURE.md','DATABASE-SCHEMA.md','DATA-CONTRACTS.md')
foreach($name in $required){if(!(Test-Path -LiteralPath (Join-Path $root $name))){throw "Missing required public document: $name"}}
'Publication tree checks passed.'
