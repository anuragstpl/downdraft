@echo off
rem Collects what is needed to see why Slipstream will not start. Changes nothing.
rem The result is written to diagnose-log.txt next to this file.
setlocal EnableExtensions
cd /d "%~dp0"
set "OUT=%~dp0diagnose-log.txt"
echo Slipstream diagnose %DATE% %TIME% > "%OUT%"
echo ---- processes named Slipstream >> "%OUT%"
tasklist /V /FI "IMAGENAME eq Slipstream.exe" >> "%OUT%" 2>&1
echo ---- who has port 47615 >> "%OUT%"
netstat -ano | findstr ":47615" >> "%OUT%" 2>&1
echo ---- reserved port ranges >> "%OUT%"
netsh interface ipv4 show excludedportrange protocol=tcp >> "%OUT%" 2>&1
echo ---- installed program >> "%OUT%"
dir "%LOCALAPPDATA%\Programs\Slipstream" >> "%OUT%" 2>&1
echo ---- the app's own log (last lines) >> "%OUT%"
powershell -NoProfile -Command "$p = Join-Path $env:APPDATA 'Slipstream\slipstream.log'; if (Test-Path $p) { Get-Content $p -Tail 40 } else { 'no slipstream.log yet' }" >> "%OUT%" 2>&1
echo ---- recent application errors in the Windows event log >> "%OUT%"
wevtutil qe Application /c:4 /rd:true /f:text /q:"*[System[(Level=2) and (EventID=1000 or EventID=1001 or EventID=1026)]]" >> "%OUT%" 2>&1
echo ---- done >> "%OUT%"
echo.
echo   Done. The details are in diagnose-log.txt next to this file.
timeout /t 4 >nul
