@echo off
rem Builds Downdraft and installs it for the current user (no admin rights needed):
rem   - program:   %LOCALAPPDATA%\Programs\Downdraft\Downdraft.exe
rem   - shortcut:  Start menu > Downdraft
rem Everything it prints also goes to install-log.txt next to this file.
setlocal EnableExtensions
cd /d "%~dp0"
set "LOG=%~dp0install-log.txt"
echo Downdraft install started %DATE% %TIME% > "%LOG%"

echo.
echo   Downdraft installer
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
set "DEST=%LOCALAPPDATA%\Programs\Downdraft"
set "OLD=%LOCALAPPDATA%\Programs\Slipstream"
if not exist "%DEST%" mkdir "%DEST%"
rem An update cannot replace the program while it is running: ask it to close first.
rem (A normal close request, not a forced kill; unfinished downloads continue after the restart.)
rem Slipstream.exe is the name the program had before version 1.1.
for %%N in (Downdraft.exe Slipstream.exe) do call :close_running %%N
copy /Y "target\release\downdraft.exe" "%DEST%\Downdraft.exe" >> "%LOG%" 2>&1
if errorlevel 1 goto :copy_failed
powershell -NoProfile -Command "$w = New-Object -ComObject WScript.Shell; $l = $w.CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'Downdraft.lnk')); $l.TargetPath = (Join-Path $env:LOCALAPPDATA 'Programs\Downdraft\Downdraft.exe'); $l.WorkingDirectory = (Join-Path $env:LOCALAPPDATA 'Programs\Downdraft'); $l.Description = 'Downdraft download manager'; $l.Save()" >> "%LOG%" 2>&1
if errorlevel 1 echo Shortcut could not be created >> "%LOG%"
rem Remove the copy installed under the old name. Its settings and download list are
rem carried over by the program itself the first time it starts.
if exist "%OLD%\Slipstream.exe" (
  echo Removing the old Slipstream program >> "%LOG%"
  del /Q "%OLD%\Slipstream.exe" >> "%LOG%" 2>&1
  rmdir "%OLD%" >> "%LOG%" 2>&1
  powershell -NoProfile -Command "$p = Join-Path ([Environment]::GetFolderPath('Programs')) 'Slipstream.lnk'; if (Test-Path $p) { Remove-Item $p }" >> "%LOG%" 2>&1
)

echo   [4/4] Starting Downdraft...
start "" "%DEST%\Downdraft.exe"
echo RESULT=OK >> "%LOG%"
echo.
echo   Done. Downdraft is in your Start menu. This window closes by itself.
timeout /t 6 >nul
exit /b 0

:close_running
tasklist /FI "IMAGENAME eq %1" 2>nul | find /I "%1" >nul
if errorlevel 1 exit /b 0
echo         Closing the running %1...
echo Closing the running %1 >> "%LOG%"
taskkill /IM %1 >> "%LOG%" 2>&1
timeout /t 4 >nul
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
echo   Could not replace Downdraft.exe. Close Downdraft if it is running, then run this file again.
goto :fail

:fail
echo.
pause
exit /b 1
