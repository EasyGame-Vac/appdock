param(
    [switch]$NoBuild,
    [switch]$NoLaunch
)

# Build and restart ONLY the workspace debug (dev) AppDock.
# Never stop or overwrite the installed release build by image name.
# Usage: .\scripts\dev-restart.ps1 [-NoBuild] [-NoLaunch]

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$debugExe = Join-Path $root 'target\debug\appdock-desktop.exe'
$debugExeFull = [System.IO.Path]::GetFullPath($debugExe)

# Match ExecutablePath exactly; never kill all appdock-desktop.exe processes.
$running = Get-CimInstance Win32_Process -Filter "Name = 'appdock-desktop.exe'" | Where-Object {
    $_.ExecutablePath -and ([System.IO.Path]::GetFullPath($_.ExecutablePath) -ieq $debugExeFull)
}
foreach ($proc in $running) {
    $gp = Get-Process -Id $proc.ProcessId -ErrorAction SilentlyContinue
    if ($null -eq $gp) { continue }
    $closed = $gp.CloseMainWindow()
    if (-not $closed -or -not $gp.WaitForExit(3000)) {
        Stop-Process -Id $gp.Id -Force -ErrorAction SilentlyContinue
        try { $gp.WaitForExit(3000) | Out-Null } catch { $null = $_ }
    }
    Write-Host "Stopped dev AppDock PID $($proc.ProcessId)"
}

if (-not $NoBuild) {
    & (Join-Path $PSScriptRoot 'dev.ps1') build -p appdock-desktop
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

if (-not (Test-Path -LiteralPath $debugExe)) {
    throw "Dev executable not found: $debugExe"
}
if (-not $NoLaunch) {
    Start-Process -FilePath $debugExe -WorkingDirectory $root
    Write-Host "Started dev AppDock: $debugExe"
}
