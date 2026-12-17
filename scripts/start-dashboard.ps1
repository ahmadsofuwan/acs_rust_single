param(
    [int]$Port = 8080,
    [switch]$NoBrowser
)

$DashboardDir = Join-Path (Split-Path -Parent $PSScriptRoot) "dashboard"
$Url = "http://127.0.0.1:$Port"

Write-Host "Dashboard aktif di $Url" -ForegroundColor Cyan
Write-Host "Tekan Ctrl+C untuk mematikan (0 MB RAM saat tidak digunakan)." -ForegroundColor DarkGray

if (-not $NoBrowser) {
    Start-Process $Url
}

python -m http.server $Port --bind 127.0.0.1 -d $DashboardDir
