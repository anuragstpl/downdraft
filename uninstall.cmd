@echo off
rem Removes what install.cmd put on this computer. Your downloads are not touched.
rem Settings and the download list stay in %APPDATA%\Downdraft; delete that folder too if you want a clean slate.
setlocal EnableExtensions
echo.
echo   Removing Downdraft...
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v Downdraft /f >nul 2>&1
rem Left over from before version 1.1, when the program was called Slipstream.
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v Slipstream /f >nul 2>&1
powershell -NoProfile -Command "$p = Join-Path ([Environment]::GetFolderPath('Programs')) 'Downdraft.lnk'; if (Test-Path $p) { Remove-Item $p }"
if exist "%LOCALAPPDATA%\Programs\Downdraft\Downdraft.exe" del /Q "%LOCALAPPDATA%\Programs\Downdraft\Downdraft.exe"
if exist "%LOCALAPPDATA%\Programs\Downdraft\Downdraft.exe" (
  echo   Downdraft is still running. Close it and run this file again.
) else (
  rmdir "%LOCALAPPDATA%\Programs\Downdraft" >nul 2>&1
  echo   Done.
)
echo.
pause
