@echo off
rem Opens the Iron Gallery from this checkout, preferring the release build.
cd /d "%~dp0"
if exist target\release\iron-gallery.exe (
    echo Running iron-gallery ^(release^)...
    target\release\iron-gallery.exe %*
    goto :end
)
if exist target\debug\iron-gallery.exe (
    echo Running iron-gallery ^(debug, slower^)...
    target\debug\iron-gallery.exe %*
    goto :end
)
echo No executable found. Build it first with:
echo     cargo build --release -p iron-gallery
exit /b 1
:end
