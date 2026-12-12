@echo off
setlocal EnableExtensions
cd /d "%~dp0.."
set "PACKAGE_VERSION="
for /f "tokens=3" %%V in ('findstr /b /c:"version =" Cargo.toml') do set "PACKAGE_VERSION=%%~V"
if not "%PACKAGE_VERSION%"=="1.0.0" (
    echo.
    echo DebtChaser is version %PACKAGE_VERSION%, not v1.0.0.
    echo No compilation was started. Change the package version only when v1 is ready.
    pause
    exit /b 1
)
where cargo >nul 2>nul
if errorlevel 1 (
    echo.
    echo Rust Cargo is missing from PATH.
    echo Install Rust from https://rustup.rs/ and reopen Command Prompt.
    pause
    exit /b 1
)
echo.
echo [1/3] Running fictional-data tests...
cargo test --release
if errorlevel 1 goto failed
echo.
echo [2/3] Building the Windows release executable...
cargo build --release
if errorlevel 1 goto failed
if not exist "target\release\debtchaser.exe" goto failed
echo.
echo [3/3] Creating the portable ZIP and SHA-256 checksum...
if not exist "dist" mkdir "dist"
copy /y "target\release\debtchaser.exe" "dist\DebtChaser.exe" >nul
if errorlevel 1 goto failed
powershell -NoProfile -NonInteractive -Command "Compress-Archive -LiteralPath 'dist\DebtChaser.exe' -DestinationPath 'dist\DebtChaser-v1.0.0-windows-x64.zip' -Force"
if errorlevel 1 goto failed
powershell -NoProfile -NonInteractive -Command "$h = (Get-FileHash -Algorithm SHA256 'dist\DebtChaser-v1.0.0-windows-x64.zip').Hash.ToLowerInvariant(); Set-Content -Encoding Ascii -Path 'dist\SHA256SUMS.txt' -Value ($h + '  DebtChaser-v1.0.0-windows-x64.zip')"
if errorlevel 1 goto failed
echo.
echo SUCCESS. Files are in the dist folder:
echo   DebtChaser.exe
echo   DebtChaser-v1.0.0-windows-x64.zip
echo   SHA256SUMS.txt
echo.
echo Nothing was uploaded or published.
pause
exit /b 0
:failed
echo.
echo Build or validation failed. No release was published.
pause
exit /b 1
