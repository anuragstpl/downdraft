@echo off
rem Builds Slipstream and installs it for the current user (no admin rights needed):
rem   - program:   %LOCALAPPDATA%\Programs\Slipstream\Slipstream.exe
rem   - shortcut:  Start menu > Slipstream
rem Everything it prints also goes to install-log.txt next to this file.
setlocal EnableExtensions
cd /d "%~dp0"
set "LOG=%~dp0install-log.txt"
echo Slipstream install started %DATE% %TIME% > "%LOG%"

echo.
echo   Slipstream installer
echo   --------------------
echo   [1/4] Looking for Rust...
where cargo >nul 2>&1
if errorlevel 1 if exist "%USERPROFILE%\.cargo\bin\cargo.exe" set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >> "%LOG%" 2>&1
if errorlevel 1 goto :no_rust
cargo --version >> "%LOG%" 2>&1
rustc -vV >> "%LOG%" 2>&1

echo   [2/4] Building. The first build takes several minutes...
echo ---- cargo build ---- >> "%LOG%"
cargo build --release --locked >> "%LOG%" 2>&1
if errorlevel 1 goto :build_failed

echo   [3/4] Installing...
set "DEST=%LOCALAPPDATA%\Programs\Slipstream"
if not exist "%DEST%" mkdir "%DEST%"
rem An update cannot replace the program while it is running: ask it to close first.
rem (A normal close request, not a forced kill; unfinished downloads continue after the restart.)
tasklist /FI "IMAGENAME eq Slipstream.exe" 2>nul | find /I "Slipstream.exe" >nul
if not errorlevel 1 (
  echo         Closing the running Slipstream...
  echo Closing the running Slipstream >> "%LOG%"
  taskkill /IM Slipstream.exe >> "%LOG%" 2>&1
  timeout /t 4 >nul
)
copy /Y "target\release\slipstream.exe" "%DEST%\Slipstream.exe" >> "%LOG%" 2>&1
if errorlevel 1 goto :copy_failed
powershell -NoProfile -Command "$w = New-Object -ComObject WScript.Shell; $l = $w.CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'Slipstream.lnk')); $l.TargetPath = (Join-Path $env:LOCALAPPDATA 'Programs\Slipstream\Slipstream.exe'); $l.WorkingDirectory = (Join-Path $env:LOCALAPPDATA 'Programs\Slipstream'); $l.Description = 'Slipstream download manager'; $l.Save()" >> "%LOG%" 2>&1
if errorlevel 1 echo Shortcut could not be created >> "%LOG%"

echo   [4/4] Starting Slipstream...
start "" "%DEST%\Slipstream.exe"
echo RESULT=OK >> "%LOG%"
echo.
echo   Done. Slipstream is in your Start menu. This window closes by itself.
timeout /t 6 >nul
exit /b 0

:no_rust
echo RESULT=NO_RUST >> "%LOG%"
echo.
echo   Rust was not found. Install it from https://rustup.rs and run this file again.
goto :fail

:build_failed
echo RESULT=BUILD_FAILED >> "%LOG%"
echo.
echo   The build failed. The details are in install-log.txt.
goto :fail

:copy_failed
echo RESULT=COPY_FAILED >> "%LOG%"
echo.
echo   Could not replace Slipstream.exe. Close Slipstream if it is running, then run this file again.
goto :fail

:fail
echo.
pause
exit /b 1
