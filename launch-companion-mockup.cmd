@echo off
setlocal
cd /d "%~dp0"

set "EXE=%~dp0target\debug\companion-mockup.exe"
if not exist "%EXE%" (
    echo Building cinder companion mockup...
    cargo build -p bg-overlay-ui --no-default-features --bin companion-mockup
    if errorlevel 1 (
        echo.
        echo Build failed. Press any key to close.
        pause >nul
        exit /b 1
    )
)

start "" "%EXE%"
exit /b 0
