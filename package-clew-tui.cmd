@echo off
setlocal DisableDelayedExpansion

powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\package-tui.ps1" -AlsoLatestAlias -Install %*
set "package_result=%errorlevel%"
if "%package_result%"=="0" (
    echo Clew TUI packaging and local installation completed. Default archives: "%~dp0dist".
) else (
    echo Clew TUI packaging or local installation failed. Any completed archives are retained. See above. 1>&2
)
pause
exit /b %package_result%
