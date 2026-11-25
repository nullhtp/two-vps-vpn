@echo off
setlocal
pushd "%~dp0" || exit /b 1
where py >nul 2>nul
if errorlevel 1 (
    python -X utf8 vpn access
) else (
    py -3 -X utf8 vpn access
)
set "result=%errorlevel%"
if not "%result%"=="0" pause
popd
exit /b %result%
