# Mobilkamera – avinstallering. Kjør som administrator:
#   powershell -ExecutionPolicy Bypass -File .\uninstall.ps1

$ErrorActionPreference = 'Continue'
$Clsid   = '{7E3B2A4C-5D61-4F8A-9C2E-1B4D6F8A0C31}'
$DataDir = Join-Path $env:ProgramData 'Mobilkamera'

Get-Process mobilkamera -ErrorAction SilentlyContinue | Stop-Process -Force
# Vår adb (kabel), bare den som kjører fra Mobilkamera-mappen.
Get-Process adb -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$env:ProgramData\Mobilkamera\*" } | Stop-Process -Force
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Mobilkamera' -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force "HKLM:\SOFTWARE\Classes\CLSID\$Clsid" -ErrorAction SilentlyContinue
# Frame Server kan ha DLL-en lastet; da slettes den ved neste omstart.
Restart-Service FrameServer -Force -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force $DataDir -ErrorAction SilentlyContinue
Write-Host 'Mobilkamera er fjernet.' -ForegroundColor Green
