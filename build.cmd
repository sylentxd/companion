@echo off
rem Runs a command with the build tools (Rust and MinGW), which live in one folder of their own:
rem %LOCALAPPDATA%\cheevio-build. Used by the scripts in package.json.
setlocal
set "TOOLS=%LOCALAPPDATA%\cheevio-build"
if not exist "%TOOLS%\cargo\bin\cargo.exe" goto run
set "RUSTUP_HOME=%TOOLS%\rustup"
set "CARGO_HOME=%TOOLS%\cargo"
set "PATH=%TOOLS%\cargo\bin;%TOOLS%\mingw64\bin;%PATH%"
:run
%*
