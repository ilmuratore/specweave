[CmdletBinding()]
Param(
    [Parameter()][Alias('i')][switch]$Install,
    [Parameter()][Alias('h')][switch]$Help,
    [Parameter()][Alias('a')][string]$Architecture,
    [Parameter()][ValidateSet('stable', 'preview', 'nightly', 'dev')][string]$Channel = 'stable',
    [Parameter()][string]$LinuxRemoteServer
)

# Builds the SpecWeave installer for Windows: target\SpecWeave-<arch>.exe.
# The installer is not code signed.

. "$PSScriptRoot/lib/workspace.ps1"

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

if ($Help) {
    Write-Output "Usage: script/bundle-windows.ps1 [-Install] [-Architecture <arch>] [-Channel <channel>] [-LinuxRemoteServer <path>]"
    Write-Output "Build the SpecWeave installer for Windows."
    Write-Output ""
    Write-Output "Options:"
    Write-Output "  -Architecture, -a    Which architecture to build (x86_64 or aarch64)."
    Write-Output "  -Channel             Release channel: stable (default), preview, nightly or dev."
    Write-Output "  -LinuxRemoteServer   specweave-remote-server-linux-x86_64.gz built by script/bundle-linux,"
    Write-Output "                       for SSH and WSL workspaces on Linux hosts. Default:"
    Write-Output "                       target\specweave-remote-server-linux-x86_64.gz, if it exists."
    Write-Output "  -Install, -i         Run the installer after building."
    Write-Output "  -Help, -h            Show this help message."
    exit 0
}

$OSArchitecture = switch ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture) {
    "X64" { "x86_64" }
    "Arm64" { "aarch64" }
    default { throw "Unsupported architecture" }
}
$Architecture = if ($Architecture) { $Architecture } else { $OSArchitecture }
$target = "$Architecture-pc-windows-msvc"
$CargoOutDir = "./target/$target/release"

function Get-VSArch([string]$Arch) {
    switch ($Arch) {
        "x86_64" { "amd64" }
        "aarch64" { "arm64" }
    }
}

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vsPath) {
    throw "Visual Studio with the C++ build tools was not found"
}
Push-Location
& "$vsPath\Common7\Tools\Launch-VsDevShell.ps1" -Arch (Get-VSArch -Arch $Architecture) -HostArch (Get-VSArch -Arch $OSArchitecture)
Pop-Location

# The release channel is compiled in. Remote workspaces over SSH and Docker
# need a channel other than dev to use the bundled remote server.
$channel = $Channel
$env:ZED_RELEASE_CHANNEL = $channel
$env:RELEASE_CHANNEL = $channel

# AppUserId must match ReleaseChannel::app_id() and AppMutex must match
# ReleaseChannel::app_identifier(), which the running application uses.
$appExeName = "SpecWeave"
$appSetupName = "SpecWeave-$Architecture"
switch ($channel) {
    "stable" {
        $appId = "{{1A272570-60A3-4E1E-8406-A084969D4AE0}"
        $appIconName = "app-icon"
        $appName = "SpecWeave"
        $appMutex = "SpecWeave-Stable-Instance-Mutex"
        $regValueName = "SpecWeave"
        $appUserId = "Ilmuratore.SpecWeave"
        $appShellNameShort = "&SpecWeave"
    }
    "preview" {
        $appId = "{{4796F016-19A1-4D5F-80CD-8DC9ED5CD9C4}"
        $appIconName = "app-icon-preview"
        $appName = "SpecWeave Preview"
        $appMutex = "SpecWeave-Preview-Instance-Mutex"
        $regValueName = "SpecWeavePreview"
        $appUserId = "Ilmuratore.SpecWeave.Preview"
        $appShellNameShort = "&SpecWeave Preview"
    }
    "nightly" {
        $appId = "{{F4C2E003-119E-4E9A-94AE-79920BA800AE}"
        $appIconName = "app-icon-nightly"
        $appName = "SpecWeave Nightly"
        $appMutex = "SpecWeave-Nightly-Instance-Mutex"
        $regValueName = "SpecWeaveNightly"
        $appUserId = "Ilmuratore.SpecWeave.Nightly"
        $appShellNameShort = "&SpecWeave Nightly"
    }
    "dev" {
        $appId = "{{04A742E4-7EB7-4922-8458-CE3ECA1BBB66}"
        $appIconName = "app-icon-dev"
        $appName = "SpecWeave Dev"
        $appMutex = "SpecWeave-Dev-Instance-Mutex"
        $regValueName = "SpecWeaveDev"
        $appUserId = "Ilmuratore.SpecWeave.Dev"
        $appShellNameShort = "&SpecWeave Dev"
    }
    default { throw "Can't bundle installer for $channel." }
}

function PrepareForBundle {
    if (Test-Path "$innoDir") {
        Remove-Item -Path "$innoDir" -Recurse -Force
    }
    New-Item -Path "$innoDir" -ItemType Directory -Force
    Copy-Item -Path "$env:ZED_WORKSPACE\crates\zed\resources\windows\*" -Destination "$innoDir" -Recurse -Force
    New-Item -Path "$innoDir\bin" -ItemType Directory -Force
    New-Item -Path "$innoDir\tools" -ItemType Directory -Force
    New-Item -Path "$innoDir\remote_servers" -ItemType Directory -Force
    rustup target add $target
}

function GenerateLicenses {
    . $PSScriptRoot/generate-licenses.ps1
}

function BuildSpecWeave {
    Write-Output "Building SpecWeave, its CLI and the update helper, for channel: $channel"
    cargo --config .cargo/bundle-config.toml build --release --package zed --package cli --package auto_update_helper --package specweave_docs_mcp --target $target
    Copy-Item -Path "$CargoOutDir\specweave.exe" -Destination "$innoDir\$appExeName.exe" -Force
    Copy-Item -Path "$CargoOutDir\specweave-docs-mcp.exe" -Destination "$innoDir\specweave-docs-mcp.exe" -Force
    Copy-Item -Path "$CargoOutDir\cli.exe" -Destination "$innoDir\bin\specweave.exe" -Force
    Move-Item -Path "$innoDir\zed.sh" -Destination "$innoDir\bin\specweave" -Force
    Copy-Item -Path "$CargoOutDir\auto-update-helper.exe" -Destination "$innoDir\tools\auto_update_helper.exe" -Force
}

function BuildRemoteServers {
    Write-Output "Building remote_server for $target"
    cargo --config .cargo/bundle-config.toml build --release --package remote_server --target $target

    # SSH clients expect remote_server.exe inside the archive.
    $staging = "$innoDir\remote_server_staging"
    New-Item -Path $staging -ItemType Directory -Force
    Copy-Item -Path "$CargoOutDir\remote-server.exe" -Destination "$staging\remote_server.exe" -Force
    Compress-Archive -Path "$staging\remote_server.exe" -DestinationPath "$innoDir\remote_servers\specweave-remote-server-windows-$Architecture.zip" -Force
    Remove-Item -Path $staging -Recurse -Force

    $linuxServer = if ($LinuxRemoteServer) {
        $LinuxRemoteServer
    } else {
        "$env:ZED_WORKSPACE\target\specweave-remote-server-linux-x86_64.gz"
    }
    if (Test-Path $linuxServer) {
        Copy-Item -Path $linuxServer -Destination "$innoDir\remote_servers\specweave-remote-server-linux-x86_64.gz" -Force
    } elseif ($LinuxRemoteServer) {
        throw "Linux remote server not found: $LinuxRemoteServer"
    } else {
        Write-Host "====== WARNING ======"
        Write-Host "No Linux remote server: SSH and WSL workspaces on Linux hosts will not work."
        Write-Host "Build it with script/bundle-linux (for example in WSL) and pass -LinuxRemoteServer."
        Write-Host "====== WARNING ======"
    }
}

function CollectPdfium {
    & "$PSScriptRoot\download-pdfium.ps1" -Destination "$innoDir\pdfium"
    Move-Item -Path "$innoDir\pdfium\pdfium.dll" -Destination "$innoDir\pdfium.dll" -Force
    New-Item -Path "$innoDir\licenses" -ItemType Directory -Force
    Move-Item -Path "$innoDir\pdfium\licenses" -Destination "$innoDir\licenses\pdfium" -Force
    Remove-Item -Path "$innoDir\pdfium" -Recurse -Force
}

function DownloadConpty {
    $url = "https://github.com/microsoft/terminal/releases/download/v1.25.3131.0/Microsoft.Windows.Console.ConPTY.1.25.261109001.nupkg"
    $zipPath = ".\Microsoft.Windows.Console.ConPTY.1.25.261109001.nupkg"
    Invoke-WebRequest -Uri $url -OutFile $zipPath
    if ((Get-FileHash $zipPath).Hash -ne '2d4f846e9b59ab85977d4d15022c696b36e5400f6320608be1c75d3d0195fee7') {
        throw 'ConPTY package checksum mismatch'
    }
    Expand-Archive -Path $zipPath -DestinationPath ".\conpty" -Force
}

function CollectConpty {
    if ($Architecture -eq "aarch64") {
        New-Item -Type Directory -Path "$innoDir\arm64" -Force
        Move-Item -Path ".\conpty\build\native\runtimes\arm64\OpenConsole.exe" -Destination "$innoDir\arm64\OpenConsole.exe" -Force
        Move-Item -Path ".\conpty\runtimes\win-arm64\native\conpty.dll" -Destination "$innoDir\conpty.dll" -Force
    }
    else {
        New-Item -Type Directory -Path "$innoDir\x64" -Force
        New-Item -Type Directory -Path "$innoDir\arm64" -Force
        Move-Item -Path ".\conpty\build\native\runtimes\x64\OpenConsole.exe" -Destination "$innoDir\x64\OpenConsole.exe" -Force
        Move-Item -Path ".\conpty\build\native\runtimes\arm64\OpenConsole.exe" -Destination "$innoDir\arm64\OpenConsole.exe" -Force
        Move-Item -Path ".\conpty\runtimes\win-x64\native\conpty.dll" -Destination "$innoDir\conpty.dll" -Force
    }
}

function BuildInstaller {
    # winget installs Inno Setup per user or per machine, as version 6 or 7.
    $innoSetupPath = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source
    if (-not $innoSetupPath) {
        $innoSetupPath = @(
            "${env:ProgramFiles}\Inno Setup *\ISCC.exe",
            "${env:ProgramFiles(x86)}\Inno Setup *\ISCC.exe",
            "$env:LOCALAPPDATA\Programs\Inno Setup *\ISCC.exe"
        ) | ForEach-Object { Get-Item -Path $_ -ErrorAction SilentlyContinue } |
            Sort-Object { $_.VersionInfo.FileVersionRaw } -Descending |
            Select-Object -First 1 -ExpandProperty FullName
    }
    if (-not $innoSetupPath) {
        throw "Inno Setup was not found: install it with 'winget install -e --id JRSoftware.InnoSetup'"
    }

    $definitions = @{
        "AppId"          = $appId
        "AppIconName"    = $appIconName
        "OutputDir"      = "$env:ZED_WORKSPACE\target"
        "AppSetupName"   = $appSetupName
        "AppName"        = $appName
        "AppDisplayName" = $appName
        "RegValueName"   = $regValueName
        "AppMutex"       = $appMutex
        "AppExeName"     = $appExeName
        "ResourcesDir"   = "$innoDir"
        "ShellNameShort" = $appShellNameShort
        "AppUserId"      = $appUserId
        "Version"        = "$env:RELEASE_VERSION"
        "SourceDir"      = "$env:ZED_WORKSPACE"
    }
    $innoArgs = @("$innoDir\zed.iss")
    foreach ($key in $definitions.Keys) {
        $innoArgs += "/d$key=`"$($definitions[$key])`""
    }

    Write-Host "Running Inno Setup: $innoSetupPath $innoArgs"
    $process = Start-Process -FilePath $innoSetupPath -ArgumentList $innoArgs -NoNewWindow -Wait -PassThru
    if ($process.ExitCode -ne 0) {
        throw "Inno Setup failed: $($process.ExitCode)"
    }
}

ParseZedWorkspace
$innoDir = "$env:ZED_WORKSPACE\inno\$Architecture"

PrepareForBundle
GenerateLicenses
BuildSpecWeave
BuildRemoteServers
CollectPdfium
DownloadConpty
CollectConpty
BuildInstaller

$installer = "$env:ZED_WORKSPACE\target\$appSetupName.exe"
Write-Output "Installer: $installer"
if ($Install) {
    Start-Process -FilePath $installer
}
