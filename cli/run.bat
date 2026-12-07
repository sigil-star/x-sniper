@echo off
rem Starts x sniper. Finds Python, and offers to install it if it's missing.
setlocal
cd /d "%~dp0"

where py >nul 2>nul && (py -3 x_sniper.py %* & goto :end)
where python >nul 2>nul && (python x_sniper.py %* & goto :end)

echo.
echo   x sniper needs Python 3.9 or newer, and it isn't installed.
echo.
where winget >nul 2>nul || (
  echo   Get it from https://www.python.org/downloads/ ^(tick "Add python.exe to PATH"^),
  echo   then run this file again.
  goto :end
)
set /p ANSWER=  Install it now with winget? [Y/n] 
if /i "%ANSWER%"=="n" goto :end
winget install --id Python.Python.3.12 -e --accept-package-agreements --accept-source-agreements
echo.
echo   Done. Close this window and run run.bat again so Windows picks up Python.

:end
echo.
pause
