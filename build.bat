@echo off
rem Windows: builds the bot and copies it into the dist folder.
cd /d "%~dp0"

rem The CMake and Rust installers do not always add themselves to PATH.
if exist "%ProgramFiles%\CMake\bin\cmake.exe" set "PATH=%PATH%;%ProgramFiles%\CMake\bin"
if exist "%USERPROFILE%\.cargo\bin\cargo.exe" set "PATH=%PATH%;%USERPROFILE%\.cargo\bin"

where cargo >nul 2>nul || goto no_cargo
where cmake >nul 2>nul || goto no_cmake

cargo build --release || goto failed
if not exist dist mkdir dist
copy /y target\release\mercan-music-bot.exe dist\ >nul || goto failed
copy /y THIRD_PARTY_LICENSES.md dist\ >nul
echo.
echo Done. Start the bot by double-clicking dist\mercan-music-bot.exe
goto end

:no_cargo
echo ERROR: Rust is not installed. See README.md
goto end
:no_cmake
echo ERROR: CMake is not installed. See README.md
goto end
:failed
echo ERROR: the build failed. See the messages above.

:end
pause
