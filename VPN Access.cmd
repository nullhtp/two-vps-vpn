@echo off
setlocal
if exist "%~dp0VPNAccess.exe" goto native
cargo run --quiet --locked --release --manifest-path "%~dp0Cargo.toml" -p vpn-desktop -- %*
exit /b %errorlevel%
:native
"%~dp0VPNAccess.exe" %*
exit /b %errorlevel%
