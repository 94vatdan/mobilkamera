# Bygger Windows-delen på en Windows-PC med Rust installert (https://rustup.rs).
#   powershell -ExecutionPolicy Bypass -File .\build.ps1
# Resultat: dist\mobilkamera.exe, dist\mobilkamera_vcam.dll, install.ps1, uninstall.ps1

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# Oppdaterings-URL fra ../release.conf (GITHUB_REPO=brukernavn/repo).
$conf = Get-Content (Join-Path $PSScriptRoot '..\release.conf') | Where-Object { $_ -match '^GITHUB_REPO=' }
$repo = ($conf -split '=', 2)[1].Trim()
$env:MOBILKAMERA_UPDATE_URL = "https://github.com/$repo/releases/latest/download/latest.json"
Write-Host "Oppdateringer hentes fra $env:MOBILKAMERA_UPDATE_URL"

cargo build --release -p mobilkamera -p mobilkamera-vcam
if ($LASTEXITCODE -ne 0) { throw 'Bygging feilet' }

New-Item -ItemType Directory -Force -Path dist | Out-Null
Copy-Item -Force target\release\mobilkamera.exe dist\
Copy-Item -Force target\release\mobilkamera_vcam.dll dist\
Copy-Item -Force install.ps1, uninstall.ps1 dist\
Write-Host 'Ferdig: windows\dist' -ForegroundColor Green
