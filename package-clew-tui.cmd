@echo off
setlocal DisableDelayedExpansion

powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\package-tui.ps1" -AlsoLatestAlias %*
set "package_result=%errorlevel%"
if "%package_result%"=="0" (
    echo The Clew TUI Windows x64 archive is in "%~dp0dist".
) else (
    echo Packaging Clew TUI failed. See the output above. 1>&2
)
pause
exit /b %package_result%
