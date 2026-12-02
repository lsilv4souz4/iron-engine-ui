@echo off
rem Opens Iron Gallery in the browser (WebGPU: Chrome or Edge).
rem Starts a local server reachable only from this computer (127.0.0.1); closing this window stops it.
rem Build first with: sh tools/build-web.sh
rem To test without opening the browser: set IRON_GALLERY_NO_BROWSER=1
rem To use another browser: set IRON_GALLERY_BROWSER=path_to_executable
setlocal
title Iron Gallery Web - close this window to stop it
cd /d "%~dp0"
set PORT=8765
set URL=http://127.0.0.1:%PORT%/

if not exist "examples\iron-gallery\web\pkg\iron_gallery_bg.wasm" (
    echo The web version has not been built yet. Run first:
    echo     sh tools/build-web.sh
    pause
    exit /b 1
)
where node >nul 2>&1
if errorlevel 1 (
    echo Node.js not found. It only serves the static files of the gallery.
    pause
    exit /b 1
)

set "BROWSER="
if defined IRON_GALLERY_BROWSER set "BROWSER=%IRON_GALLERY_BROWSER%"
for %%P in (
    "%ProgramFiles%\Google\Chrome\Application\chrome.exe"
    "%ProgramFiles(x86)%\Google\Chrome\Application\chrome.exe"
    "%LocalAppData%\Google\Chrome\Application\chrome.exe"
    "%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe"
    "%ProgramFiles%\Microsoft\Edge\Application\msedge.exe"
) do if not defined BROWSER if exist %%P set "BROWSER=%%~P"

rem Server already running in another window of this gallery: just open the browser.
rem An old server (without POST /__telemetry) loses the telemetry silently:
rem the current one answers 400 to an invalid body; an old one answers 404/405.
curl.exe -s -o nul --max-time 1 "%URL%" >nul 2>&1
if errorlevel 1 goto :start_server
set "STATUS="
for /f %%S in ('curl.exe -s -o nul -w "%%{http_code}" --max-time 2 -X POST --data "x" "%URL%__telemetry"') do set "STATUS=%%S"
if "%STATUS%"=="400" (
    call :open_browser 0
    exit /b 0
)
echo Old gallery server on port %PORT% (without telemetry). Replacing it...
powershell -NoProfile -Command "$c = Get-NetTCPConnection -LocalPort %PORT% -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1; if (-not $c) { exit 0 }; $p = Get-CimInstance Win32_Process -Filter ('ProcessId = ' + $c.OwningProcess); if ($p.CommandLine -like '*serve-web.mjs*') { Stop-Process -Id $p.ProcessId -Force; Start-Sleep -Milliseconds 500; exit 0 } else { exit 1 }"
if errorlevel 1 (
    echo Port %PORT% is in use by another program. Close it and try again.
    pause
    exit /b 1
)

:start_server

call :open_browser 2
node tools\serve-web.mjs %PORT%
exit /b %errorlevel%

:open_browser
if defined IRON_GALLERY_NO_BROWSER exit /b 0
if defined BROWSER (
    start "" /b powershell -NoProfile -WindowStyle Hidden -Command "Start-Sleep -Seconds %1; Start-Process -FilePath '%BROWSER%' -ArgumentList '--app=%URL%'"
) else (
    echo Chrome or Edge not found; opening the default browser ^(it needs WebGPU^).
    start "" /b powershell -NoProfile -WindowStyle Hidden -Command "Start-Sleep -Seconds %1; Start-Process '%URL%'"
)
exit /b 0
