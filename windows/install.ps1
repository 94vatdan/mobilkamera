# Mobilkamera – installasjon på Windows 11.
# Kjør én gang som administrator i mappen der mobilkamera.exe og mobilkamera_vcam.dll ligger:
#   Høyreklikk Start → «Terminal (administrator)», og kjør:
#   powershell -ExecutionPolicy Bypass -File .\install.ps1
# Etter dette oppdaterer appen seg selv; du trenger ikke kjøre skriptet igjen.

$ErrorActionPreference = 'Stop'
$Clsid   = '{7E3B2A4C-5D61-4F8A-9C2E-1B4D6F8A0C31}'
$DataDir = Join-Path $env:ProgramData 'Mobilkamera'
$AppDir  = Join-Path $DataDir 'app'
$Exe     = Join-Path $AppDir 'mobilkamera.exe'
$Dll     = Join-Path $AppDir 'mobilkamera_vcam.dll'

$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Host 'Kjør skriptet som administrator (Terminal (administrator)).' -ForegroundColor Red
    exit 1
}
if ([Environment]::OSVersion.Version.Build -lt 22000) {
    Write-Host 'Mobilkamera krever Windows 11 (virtuelle kameraer finnes ikke i Windows 10).' -ForegroundColor Red
    exit 1
}

# Brukeren som skal kjøre appen (den som er logget inn, ikke administratorkontoen).
$LoggedIn = (Get-CimInstance Win32_ComputerSystem).UserName
if (-not $LoggedIn) { $LoggedIn = "$env:USERDOMAIN\$env:USERNAME" }

Write-Host 'Stopper eventuell kjørende Mobilkamera …'
Get-Process mobilkamera -ErrorAction SilentlyContinue | Stop-Process -Force
# Vår adb (kabel), bare den som kjører fra Mobilkamera-mappen.
Get-Process adb -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$env:ProgramData\Mobilkamera\*" } | Stop-Process -Force
Start-Sleep -Milliseconds 500

Write-Host "Kopierer filer til $AppDir …"
New-Item -ItemType Directory -Force -Path $AppDir | Out-Null
# En ny installasjon bruker DLL-en den legger inn, ikke en tidligere oppdatert versjon.
Remove-Item -ErrorAction SilentlyContinue (Join-Path $AppDir 'vcam-current.txt')
Copy-Item -Force (Join-Path $PSScriptRoot 'mobilkamera.exe') $Exe
Copy-Item -Force (Join-Path $PSScriptRoot 'mobilkamera_vcam.dll') $Dll
# Googles adb, for kabel (USB).
foreach ($f in 'adb.exe', 'AdbWinApi.dll', 'AdbWinUsbApi.dll') {
    $src = Join-Path $PSScriptRoot $f
    if (Test-Path $src) { Copy-Item -Force $src (Join-Path $AppDir $f) }
}

# Tilgang:
#  - Din bruker: endre (auto-oppdatering og phone.txt).
#  - LOCAL SERVICE (Windows Frame Server, som laster kamera-DLL-en): endre (logg og «i bruk»-fil).
#  - Andre brukere: bare lese.
Write-Host 'Setter tilganger …'
icacls $DataDir /inheritance:r /grant:r "*S-1-5-18:(OI)(CI)F" "*S-1-5-32-544:(OI)(CI)F" "*S-1-5-19:(OI)(CI)M" "*S-1-5-32-545:(OI)(CI)RX" "${LoggedIn}:(OI)(CI)M" | Out-Null

Write-Host 'Registrerer kamerakilden …'
$Key = "HKLM:\SOFTWARE\Classes\CLSID\$Clsid"
New-Item -Force -Path $Key | Out-Null
Set-ItemProperty -Path $Key -Name '(default)' -Value 'Mobilkamera'
New-Item -Force -Path "$Key\InprocServer32" | Out-Null
Set-ItemProperty -Path "$Key\InprocServer32" -Name '(default)' -Value $Dll
Set-ItemProperty -Path "$Key\InprocServer32" -Name 'ThreadingModel' -Value 'Both'

Write-Host 'Starter automatisk ved pålogging …'
Set-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Mobilkamera' -Value "`"$Exe`""

Write-Host 'Starter Mobilkamera …'
# Start som vanlig bruker (ikke administrator) via Utforsker.
Start-Process explorer.exe -ArgumentList "`"$Exe`""

Write-Host ''
Write-Host 'Ferdig! Ikonet ligger i systemstatusfeltet nede til høyre.' -ForegroundColor Green
Write-Host 'Åpne Mobilkamera-appen på mobilen, og velg «Mobilkamera» som kamera i Discord.'
