@echo off
setlocal
cd /d "%~dp0"
if exist "target\debug\overlay-mockup.exe" (
    start "" "target\debug\overlay-mockup.exe"
) else (
    cargo run -p bg-overlay-ui --no-default-features --bin overlay-mockup
)
