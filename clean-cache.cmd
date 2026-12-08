@echo off
setlocal EnableExtensions DisableDelayedExpansion

set "ROOT_DIR=%~dp0"
set "TARGET_DIR=%ROOT_DIR%CodebaseAgent\target"
set "DEV_INSTALL_DIR=%TARGET_DIR%\dev-install"
set "NON_INTERACTIVE=0"
set "MODE="

if /I "%~1"=="--status" (
    set "NON_INTERACTIVE=1"
    set "MODE=status"
) else if /I "%~1"=="--keep-packaging" (
    set "NON_INTERACTIVE=1"
    set "MODE=1"
) else if /I "%~1"=="--all" (
    set "NON_INTERACTIVE=1"
    set "MODE=2"
) else if not "%~1"=="" (
    echo Usage: %~nx0 [--status ^| --keep-packaging ^| --all]
    exit /b 2
)

echo ========================================================
echo  CodebaseAgent Build Cache Cleaner
echo ========================================================
call :show_usage

if /I "%MODE%"=="status" exit /b 0

if not exist "%TARGET_DIR%" (
    echo Nothing to clean. "%TARGET_DIR%" does not exist.
    goto :done
)

if "%NON_INTERACTIVE%"=="0" (
    echo.
    echo Choose cleanup mode:
    echo   [1] Clean debug/test/temp caches ONLY ^(keep target\dev-install for fast packaging^)
    echo   [2] Clean ENTIRE CodebaseAgent\target ^(including dev-install; next package rebuilds release^)
    echo   [3] Cancel
    echo.
    choice /C 123 /N /M "Enter choice (1/2/3): "
    if errorlevel 3 (
        echo Cancelled.
        goto :done
    )
    if errorlevel 2 (
        set "MODE=2"
    ) else (
        set "MODE=1"
    )
)

echo.
if "%MODE%"=="1" (
    echo Cleaning non-packaging caches in "%TARGET_DIR%"...
    for /D %%D in ("%TARGET_DIR%\*") do (
        if /I not "%%~nxD"=="dev-install" (
            echo   Removing dir: %%~nxD
            rmdir /s /q "%%~fD"
        )
    )
    for %%F in ("%TARGET_DIR%\*") do (
        del /f /q "%%~fF" >nul 2>&1
    )
) else if "%MODE%"=="2" (
    echo Cleaning ENTIRE "%TARGET_DIR%"...
    rmdir /s /q "%TARGET_DIR%"
)

echo.
echo Cleanup finished. Current usage:
call :show_usage

:done
if "%NON_INTERACTIVE%"=="0" (
    echo.
    pause
)
exit /b 0

:show_usage
powershell -NoProfile -Command ^
  "$t = '%TARGET_DIR%'; $d = '%DEV_INSTALL_DIR%';" ^
  "function Get-SizeGB($p) {" ^
  "  if (-not (Test-Path -LiteralPath $p)) { return 0 }" ^
  "  $out = robocopy $p NULL /L /S /BYTES /NFL /NDL /NJH /XJ /R:0 /W:0;" ^
  "  $m = ($out | Select-String '^\s*Bytes\s*:').Line;" ^
  "  if ($m -match 'Bytes\s*:\s*(\d+)') { return [math]::Round([int64]$Matches[1] / 1GB, 3) }" ^
  "  return 0" ^
  "}" ^
  "$total = Get-SizeGB $t;" ^
  "$pkg = Get-SizeGB $d;" ^
  "$other = [math]::Round([math]::Max(0, $total - $pkg), 3);" ^
  "Write-Host ('  target total       : ' + $total + ' GB');" ^
  "Write-Host ('  target\dev-install : ' + $pkg + ' GB (used by package-codebaseagent.cmd)');" ^
  "Write-Host ('  other caches       : ' + $other + ' GB (debug/tests/temp)');"
exit /b 0
