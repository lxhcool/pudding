@echo off
setlocal
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\NativeDock\Deploy-Native.ps1" %*
set "CODE=%ERRORLEVEL%"
if not "%CODE%"=="0" (
    echo.
    echo [Pudding Deploy] Failed with exit code %CODE%.
    echo %cmdcmdline% | find /i "/c" >nul && pause
)
exit /b %CODE%
