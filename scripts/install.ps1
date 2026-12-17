# Installs (or updates) Volt for the current user by downloading the latest
# release's installer and running it silently.
#
#   irm https://raw.githubusercontent.com/vyeos/volt/main/scripts/install.ps1 | iex
#
# To uninstall (same as Settings > Apps > Volt > Uninstall):
#
#   & ([scriptblock]::Create((irm https://raw.githubusercontent.com/vyeos/volt/main/scripts/install.ps1))) -Uninstall
#
# The installer puts Volt in %LOCALAPPDATA%\Programs\Volt and adds a Start
# menu entry, `volt` on PATH and an entry in Settings > Apps. Nothing here
# needs administrator rights; Volt asks for them (UAC) only for the changes
# that need them.

param(
    [switch]$Uninstall,
    # Run this installer instead of downloading the latest one.
    [string]$Installer
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue" # Invoke-WebRequest is far slower with the progress bar

$repo = "vyeos/volt"
$uninstallKey = "Software\Microsoft\Windows\CurrentVersion\Uninstall\{6B50B59F-E390-445B-9E09-17A55ED1CDD5}_is1"

function Get-UninstallEntry {
    foreach ($root in "HKCU:", "HKLM:") {
        $entry = Get-ItemProperty "$root\$uninstallKey" -ErrorAction SilentlyContinue
        if ($entry) { return $entry }
    }
}

if ($Uninstall) {
    Get-Process volt -ErrorAction SilentlyContinue | Stop-Process -Force
    $entry = Get-UninstallEntry
    if (-not $entry) {
        Write-Host "Volt is not installed."
        return
    }
    $uninstaller = $entry.UninstallString.Trim('"')
    Start-Process $uninstaller -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -Wait
    # The uninstaller hands over to a copy of itself and returns early; wait
    # for that copy to finish.
    for ($i = 0; $i -lt 60 -and (Get-UninstallEntry); $i++) { Start-Sleep 1 }
    if (Get-UninstallEntry) { throw "Volt's uninstaller did not finish. Try Settings > Apps > Volt > Uninstall." }
    Write-Host "Volt is uninstalled."
    return
}

if ($env:PROCESSOR_ARCHITECTURE -ne "AMD64") {
    throw "Volt is for x64 Windows PCs only."
}

$temp = Join-Path ([IO.Path]::GetTempPath()) "volt-install-$([guid]::NewGuid())"
New-Item -ItemType Directory $temp | Out-Null
try {
    if (-not $Installer) {
        $Installer = "$temp\volt-windows-x64-setup.exe"
        Write-Host "Downloading Volt..."
        Invoke-WebRequest "https://github.com/$repo/releases/latest/download/volt-windows-x64-setup.exe" -OutFile $Installer -UseBasicParsing
    }

    Write-Host "Installing Volt..."
    $setup = Start-Process $Installer -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CURRENTUSER", "/CLOSEAPPLICATIONS" -Wait -PassThru
    if ($setup.ExitCode -ne 0) { throw "The Volt installer failed (exit code $($setup.ExitCode))." }

    Write-Host ""
    Write-Host "Volt is installed. Open it from the Start menu, or run 'volt' in a new terminal."
}
finally {
    Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue
}
