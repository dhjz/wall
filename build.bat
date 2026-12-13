@echo off
setlocal EnableExtensions
cd /d "%~dp0"

rem ============================================================
rem  wall - portable package builder
rem
rem  Usage:
rem    build.bat            build + package + pause
rem    build.bat nopause    build + package (no pause, for scripts)
rem    build.bat ziponly    skip cargo, repackage existing exe
rem
rem  Rust is expected at M:\rust (portable rustup + GNU toolchain)
rem  or in %%USERPROFILE%%\.cargo. A MinGW gcc is required as linker.
rem ============================================================

set "SKIP_PAUSE="
set "ZIPONLY="
if /i "%~1"=="nopause" set "SKIP_PAUSE=1"
if /i "%~2"=="nopause" set "SKIP_PAUSE=1"
if /i "%~1"=="ziponly" set "ZIPONLY=1"
if /i "%~2"=="ziponly" set "ZIPONLY=1"

rem ---------- locate Rust ----------
if not defined CARGO_HOME if exist "M:\rust\.cargo\bin\cargo.exe" set "CARGO_HOME=M:\rust\.cargo"
if not defined RUSTUP_HOME if exist "M:\rust\.rustup" set "RUSTUP_HOME=M:\rust\.rustup"
if not defined CARGO_HOME if exist "%USERPROFILE%\.cargo\bin\cargo.exe" set "CARGO_HOME=%USERPROFILE%\.cargo"
if not defined RUSTUP_HOME if exist "%USERPROFILE%\.rustup" set "RUSTUP_HOME=%USERPROFILE%\.rustup"

rem ---------- locate MinGW linker ----------
set "MINGW_BIN="
if exist "M:\rust\w64devkit\bin\gcc.exe" set "MINGW_BIN=M:\rust\w64devkit\bin"
if not defined MINGW_BIN if exist "M:\msys64\ucrt64\bin\gcc.exe" set "MINGW_BIN=M:\msys64\ucrt64\bin"
if not defined MINGW_BIN if exist "M:\msys64\mingw64\bin\gcc.exe" set "MINGW_BIN=M:\msys64\mingw64\bin"
if not defined MINGW_BIN if exist "E:\Program\go\mingw64\bin\gcc.exe" set "MINGW_BIN=E:\Program\go\mingw64\bin"

if defined CARGO_HOME set "PATH=%CARGO_HOME%\bin;%PATH%"
if defined MINGW_BIN set "PATH=%MINGW_BIN%;%PATH%"

echo ============================================================
echo  wall portable build
echo  CARGO_HOME = %CARGO_HOME%
echo  RUSTUP_HOME= %RUSTUP_HOME%
echo  MINGW_BIN  = %MINGW_BIN%
echo ============================================================
echo.

if defined ZIPONLY goto package

where cargo >nul 2>nul
if errorlevel 1 (
    echo [ERROR] cargo not found.
    echo         Install Rust or set CARGO_HOME to your .cargo folder.
    goto fail
)

echo [1/3] cargo build --release
call cargo build --release
if errorlevel 1 (
    echo.
    echo [ERROR] cargo build failed.
    goto fail
)
echo.

:package
set "DIST=%~dp0dist"
set "STAGE=%DIST%\wall"
set "ZIP=%DIST%\wall-portable.zip"

if not exist "%~dp0target\release\wall.exe" (
    echo [ERROR] target\release\wall.exe not found. Run "build.bat" without ziponly first.
    goto fail
)

echo [2/3] staging dist\wall
if exist "%STAGE%" rmdir /s /q "%STAGE%"
mkdir "%STAGE%\assets" >nul 2>nul

copy /y "%~dp0target\release\wall.exe" "%STAGE%\wall.exe" >nul
if errorlevel 1 (
    echo [ERROR] failed to copy wall.exe
    goto fail
)

rem GNU builds import WebView2Loader.dll dynamically; ship it next to the exe.
set "WVL_FOUND="
if defined CARGO_HOME for /d %%R in ("%CARGO_HOME%\registry\src\*") do (
    for /d %%W in ("%%R\webview2-com-sys-*") do (
        if exist "%%W\x64\WebView2Loader.dll" (
            copy /y "%%W\x64\WebView2Loader.dll" "%STAGE%\WebView2Loader.dll" >nul
            set "WVL_FOUND=1"
        )
    )
)
if not defined WVL_FOUND echo [WARN] WebView2Loader.dll not found under CARGO_HOME registry; app may fail to start.
xcopy "%~dp0assets\settings" "%STAGE%\assets\settings" /e /i /y /q >nul
if errorlevel 1 (
    echo [ERROR] failed to copy assets\settings
    goto fail
)
xcopy "%~dp0assets\wallpapers" "%STAGE%\assets\wallpapers" /e /i /y /q >nul
if errorlevel 1 (
    echo [ERROR] failed to copy assets\wallpapers
    goto fail
)
copy /y "%~dp0README.md" "%STAGE%\README.md" >nul
if not exist "%STAGE%\config.json" copy /y "%~dp0config.default.json" "%STAGE%\config.json" >nul

echo [3/3] compressing wall-portable.zip
if exist "%ZIP%" del /f /q "%ZIP%"
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$ErrorActionPreference='Stop'; Compress-Archive -Path '%STAGE%\*' -DestinationPath '%ZIP%' -CompressionLevel Optimal; $mb=[math]::Round((Get-Item '%ZIP%').Length/1MB,2); Write-Host ('  zip size: ' + $mb + ' MB')"
if errorlevel 1 (
    echo [ERROR] failed to create zip
    goto fail
)

echo.
echo [OK] %ZIP%
echo      Unzip and run wall.exe (keep assets\ next to it).
echo.
if defined SKIP_PAUSE goto done
pause
goto done

:fail
echo.
if defined SKIP_PAUSE goto done
pause
exit /b 1

:done
endlocal
exit /b 0
