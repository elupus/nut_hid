@echo off
setlocal

if "%~3"=="" (
    echo Usage: %~nx0 SOURCE_PATH TARGET_HOST TARGET_PATH
    exit /b 1
)

set "SOURCE_PATH=%~1"
set "TARGET_HOST=%~2"
set "TARGET_PATH=%~3"

scp -r "%SOURCE_PATH%\nut_hid_driver_package\*" "%SOURCE_PATH%\nut_hid_cli.exe" "%~dp0install.bat" "%~dp0add.bat" "%TARGET_HOST%:%TARGET_PATH%"
if errorlevel 1 (
    echo Failed to deploy files
    exit /b 1
)

echo Finished deploying files
