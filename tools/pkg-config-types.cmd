@echo off
rem Stands in for pkg-config when tools/check-platforms.sh checks the types of
rem the Linux code on Windows: it says every system library is there. Nothing is
rem linked in a type check, so nothing else is asked of it.
echo %* | findstr /C:"--modversion" >nul && echo 99.0.0
exit /b 0
