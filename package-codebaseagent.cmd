@echo off
setlocal DisableDelayedExpansion

rem Keep explicit proxies; otherwise use the local proxy normally used for packaging.
if not defined HTTP_PROXY if defined HTTPS_PROXY set "HTTP_PROXY=%HTTPS_PROXY%"
if not defined HTTP_PROXY set "HTTP_PROXY=http://127.0.0.1:7890"
if not defined HTTPS_PROXY set "HTTPS_PROXY=%HTTP_PROXY%"
set "ELECTRON_GET_USE_PROXY=1"

pushd "%~dp0CodebaseAgent\desktop"
if errorlevel 1 (
    echo Could not open the CodebaseAgent desktop directory. 1>&2
    pause
    exit /b 1
)

call npm.cmd ci
if errorlevel 1 goto finish
call npm.cmd run package:win

:finish
set "package_result=%errorlevel%"
if "%package_result%"=="0" (
    echo The Windows x64 installer is in "%CD%\release".
) else (
    echo Packaging failed. See the output above. 1>&2
)

popd
pause
exit /b %package_result%
