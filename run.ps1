param(
    [switch]$Release,
    [switch]$BuildOnly
)

$ErrorActionPreference = "Stop"

# Ensure cargo is on PATH
$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path $cargoBin) {
    $env:PATH = "$cargoBin;$env:PATH"
}

# Auto-detect Windows SDK fxc.exe for GPUI HLSL shaders on Windows
if (-not $env:GPUI_FXC_PATH) {
    $fxc = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\fxc.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending |
        Select-Object -First 1
    if ($fxc) {
        $env:GPUI_FXC_PATH = $fxc.FullName
        Write-Host "[spotiflow] Using fxc.exe: $($env:GPUI_FXC_PATH)" -ForegroundColor DarkGray
    }
}

$argsList = @()
if ($BuildOnly) {
    $argsList += "build"
} else {
    $argsList += "run"
}
if ($Release) {
    $argsList += "--release"
}

Write-Host "[spotiflow] cargo $($argsList -join ' ')" -ForegroundColor Green
& cargo @argsList
exit $LASTEXITCODE
