@echo off
setlocal
pushd "%~dp0" || exit /b 1
py -3 -c "import sys; sys.exit(sys.version_info < (3, 9))" >nul 2>nul
if not errorlevel 1 goto use_py
python -c "import sys; sys.exit(sys.version_info < (3, 9))" >nul 2>nul
if not errorlevel 1 goto use_python
echo Install Python 3.9 or newer from https://www.python.org/downloads/windows/ and reopen VPN Access.
pause
popd
exit /b 1
:use_py
py -3 -X utf8 vpn access
goto finished
:use_python
python -X utf8 vpn access
:finished
set "result=%errorlevel%"
if not "%result%"=="0" pause
popd
exit /b %result%
