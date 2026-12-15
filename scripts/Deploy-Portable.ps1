param([Parameter(Mandatory)][string]$InstallRoot)
$ErrorActionPreference='Stop'
if($PSVersionTable.PSVersion -lt [Version]'7.4'){throw 'PowerShell 7.4 or newer is required.'}
$root=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$destination=[IO.Path]::GetFullPath($InstallRoot)
if(!(Test-Path -LiteralPath $destination)){New-Item -ItemType Directory -Path $destination|Out-Null}else{$destination=(Resolve-Path -LiteralPath $destination).Path}
$data=Join-Path $destination 'data'
foreach($name in @('library','database','downloads','cache','backups','logs','reports','quarantine')){New-Item -ItemType Directory -Force -Path (Join-Path $data $name)|Out-Null}
Push-Location $root
try { cargo +stable build --workspace --release; if($LASTEXITCODE -ne 0){throw "Release build failed ($LASTEXITCODE)"} } finally {Pop-Location}
$source=Join-Path $root 'target/release/specweave.exe'
if(!(Test-Path -LiteralPath $source)){throw 'Release CLI binary not found; no GUI is built by this workspace.'}
$sha=(Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash.ToLowerInvariant()
$version=(Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw | Select-String -Pattern 'version\s*=\s*"([^"]+)"' | ForEach-Object {$_.Matches[0].Groups[1].Value} | Select-Object -First 1)
$commit='unavailable'; try {$commit=(git -C $root rev-parse HEAD).Trim()} catch {}
$current=Join-Path $destination 'specweave.exe'; $rollback=Join-Path $destination 'rollback'; $backup=$null
if(Test-Path -LiteralPath $current){New-Item -ItemType Directory -Force -Path $rollback|Out-Null;$backup=Join-Path $rollback ((Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssZ')+'-specweave.exe');Copy-Item -LiteralPath $current -Destination $backup; if((Get-FileHash $backup -Algorithm SHA256).Hash -ne (Get-FileHash $current -Algorithm SHA256).Hash){throw 'Existing executable backup verification failed.'};$stream=$null;try{$stream=[IO.File]::Open($current,[IO.FileMode]::Open,[IO.FileAccess]::ReadWrite,[IO.FileShare]::None)}catch{throw 'Current executable is in use; deployment stopped before replacement.'}finally{if($stream){$stream.Dispose()}}}
$temp=Join-Path $destination ('specweave.exe.new-'+[Guid]::NewGuid().ToString('N'));Copy-Item -LiteralPath $source -Destination $temp;if((Get-FileHash $temp -Algorithm SHA256).Hash.ToLowerInvariant() -ne $sha){Remove-Item -LiteralPath $temp;throw 'New executable hash verification failed.'};Move-Item -LiteralPath $temp -Destination $current -Force
& $current --help; if($LASTEXITCODE -ne 0){if($backup -and (Test-Path -LiteralPath $backup)){Copy-Item -LiteralPath $backup -Destination $current -Force};throw "Post-deployment smoke test failed ($LASTEXITCODE); previous executable restored when available."}
$record=[pscustomobject]@{version=$version;installed_utc=(Get-Date).ToUniversalTime().ToString('o');commit=$commit;sha256=$sha;binary='specweave.exe';gui_available=$false};$manifestTemp=Join-Path $destination 'install-manifest.json.new';$record|ConvertTo-Json|Set-Content -LiteralPath $manifestTemp -Encoding UTF8;Move-Item -LiteralPath $manifestTemp -Destination (Join-Path $destination 'install-manifest.json') -Force

