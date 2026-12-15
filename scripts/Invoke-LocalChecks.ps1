param([ValidateSet('debug','release','all')][string]$Mode='all')
$ErrorActionPreference='Stop'
if($PSVersionTable.PSVersion -lt [Version]'7.4'){throw 'PowerShell 7.4 or newer is required.'}
$root=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $root
try {
  $checks=@(@('cargo','fmt','--all','--','--check'),@('cargo','--offline','--locked','clippy','--workspace','--all-targets','--','-D','warnings'),@('cargo','--offline','--locked','test','--workspace'))
  foreach($commandParts in $checks){& $commandParts[0] $commandParts[1..($commandParts.Count-1)];if($LASTEXITCODE -ne 0){throw "command failed ($LASTEXITCODE): $($commandParts -join ' ')"}}
  if($Mode -in @('debug','all')){cargo --offline --locked build --workspace;if($LASTEXITCODE -ne 0){throw "Debug build failed ($LASTEXITCODE)"}}
  if($Mode -in @('release','all')){cargo --offline --locked build --workspace --release;if($LASTEXITCODE -ne 0){throw "Release build failed ($LASTEXITCODE)"}}
} finally {Pop-Location}
