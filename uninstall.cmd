@echo off
rem Removes what install.cmd put on this computer. Your downloads are not touched.
rem Settings and the download list stay in %APPDATA%\Slipstream; delete that folder too if you want a clean slate.
setlocal EnableExtensions
echo.
echo   Removing Slipstream...
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v Slipstream /f >nul 2>&1
powershell -NoProfile -Command "$p = Join-Path ([Environment]::GetFolderPath('Programs')) 'Slipstream.lnk'; if (Test-Path $p) { Remove-Item $p }"
if exist "%LOCALAPPDATA%\Programs\Slipstream\Slipstream.exe" del /Q "%LOCALAPPDATA%\Programs\Slipstream\Slipstream.exe"
if exist "%LOCALAPPDATA%\Programs\Slipstream\Slipstream.exe" (
  echo   Slipstream is still running. Close it and run this file again.
) else (
  rmdir "%LOCALAPPDATA%\Programs\Slipstream" >nul 2>&1
  echo   Done.
)
echo.
pause
