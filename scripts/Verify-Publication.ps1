param([string]$Root=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path)
$ErrorActionPreference='Stop'
if($PSVersionTable.PSVersion -lt [Version]'7.4'){throw 'PowerShell 7.4 or newer is required.'}
$root=(Resolve-Path -LiteralPath $Root).Path
$forbiddenNames='(?i)(\.sqlite3?$|\.db$|\.pdf$|\.zip$|\.7z$|\.rar$|\.xlsx?$|\.log$|\.pem$|\.key$|\.pfx$|\.p12$|\.env$|credentials|token|secret|manifest-private|source-inventory|a1-baseline)'
$matches=Get-ChildItem -LiteralPath $root -File -Recurse -Force | Where-Object { $_.FullName -notmatch '\\(target|\.git|cargo-home)\\' -and ($_.Name -match $forbiddenNames -or $_.FullName -match '(?i)\\(data|library|downloads|backups|quarantine|reports)\\') }
if($matches){$matches|Select-Object FullName,Length|Format-Table -AutoSize;throw 'Potentially private or proprietary content is present in the publication tree.'}
$required=@('README.md','AGENTS.md','CONTRIBUTING.md','SECURITY.md','CHANGELOG.md','ROADMAP.md','TRACKER.md','ARCHITECTURE.md','DATABASE-SCHEMA.md','DATA-CONTRACTS.md')
foreach($name in $required){if(!(Test-Path -LiteralPath (Join-Path $root $name))){throw "Missing required public document: $name"}}
'Publication tree checks passed.'
