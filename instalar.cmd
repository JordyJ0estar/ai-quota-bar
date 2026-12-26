@echo off
if exist "%~dp0AIQuotaBar.exe" (
    start "" "%~dp0AIQuotaBar.exe" --instalar
    exit /b 0
)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0instalar.ps1"
if not "%errorlevel%"=="0" if not "%errorlevel%"=="2" pause
