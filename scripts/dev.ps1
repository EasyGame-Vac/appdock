param([Parameter(ValueFromRemainingArguments = $true)][string[]]$CargoArgs)

# Local dev helper: locate the MSVC toolchain and Windows SDK libs, then forward arguments to cargo.
# Usage: .\scripts\dev.ps1 build -p appdock-desktop
#        .\scripts\dev.ps1 run -p appdock-desktop
$ErrorActionPreference = 'Stop'

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path $vswhere)) { throw 'Visual Studio Installer (vswhere.exe) not found' }
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath | Select-Object -First 1
if (-not $vs) { throw 'Visual Studio C++ toolchain not found' }

$msvc = Get-ChildItem (Join-Path $vs 'VC\Tools\MSVC') -Directory | Sort-Object Name -Descending | Select-Object -First 1
if (-not $msvc) { throw 'MSVC directory not found' }
$msvcRoot = $msvc.FullName
$env:PATH = "$msvcRoot\bin\Hostx64\x64;$env:PATH"

$libDirs = @("$msvcRoot\lib\x64")
$sdkLib = 'C:\Program Files (x86)\Windows Kits\10\Lib'
$sdkVer = Get-ChildItem $sdkLib -Directory -ErrorAction SilentlyContinue |
    Where-Object { Test-Path (Join-Path $_.FullName 'um\x64\kernel32.lib') } |
    Sort-Object Name -Descending | Select-Object -First 1
if ($sdkVer) {
    $libDirs += (Join-Path $sdkVer.FullName 'ucrt\x64')
    $libDirs += (Join-Path $sdkVer.FullName 'um\x64')
} else {
    # The machine has no Windows SDK component; use the libs extracted from the NuGet
    # package Microsoft.Windows.SDK.CPP.x64 into %USERPROFILE%\.appdock\winsdk.
    $fallback = Join-Path $env:USERPROFILE '.appdock\winsdk'
    if (-not (Test-Path (Join-Path $fallback 'um\x64\kernel32.lib'))) {
        throw "Windows SDK libs not found at $fallback\um\x64\kernel32.lib"
    }
    $libDirs += (Join-Path $fallback 'ucrt\x64')
    $libDirs += (Join-Path $fallback 'um\x64')
}
$env:LIB = ($libDirs -join ';')

$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
# cargo writes progress to stderr; keep PowerShell from turning that into a terminating error.
$ErrorActionPreference = 'Continue'
& $cargo @CargoArgs
exit $LASTEXITCODE
