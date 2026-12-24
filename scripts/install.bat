@echo off
setlocal

:: Remove earlier versions, fails for the one used by a device
for /f "delims=" %%F in ('findstr /m /i /l /c:"root\NutHidDevice" "%SystemRoot%\INF\oem*.inf" 2^>nul') do (
    pnputil.exe /delete-driver %%~nxF
)

pnputil.exe /add-driver "%~dp0nut_hid_driver.inf" /install
set RESULT=%ERRORLEVEL%

:: No device to update (259) and reboot required (3010) are not failures
if %RESULT%==259 exit /b 0
if %RESULT%==3010 exit /b 0
exit /b %RESULT%
