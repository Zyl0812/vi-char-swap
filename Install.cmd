@echo off
rem Installs VI Character Swap (vi-char-swap.asi).
rem Drag your runner's folder (or its exe) onto this script, or double-click and paste the path.
rem Detection order:
rem   1. VODKA (vodka.exe): copies vi-char-swap.asi into its mods\ folder
rem   2. VISE (vise_core.dll): copies vi-char-swap.asi into its plugins\ folder
rem   3. Larp More Better (bin\larp*.exe with mods\): copies vi-char-swap.asi into mods\
rem   4. larp / CNF (larp.exe): copies vi-char-swap.asi as winmm.dll next to larp.exe
rem   5. Darner (darner.exe): copies vi-char-swap.asi as vi-char-swap.dll into %LOCALAPPDATA%\darner\mods
setlocal
set "SRC="
if exist "%~dp0vi-char-swap.asi" set "SRC=%~dp0vi-char-swap.asi"
if not defined SRC if exist "%~dp0dist\vi-char-swap.asi" set "SRC=%~dp0dist\vi-char-swap.asi"
if not defined SRC goto nofile

set "WHERE=%~1"
if not defined WHERE goto ask
goto find

:ask
echo.
echo Paste the path of your runner folder (or drag it onto this script) and press Enter:
echo.
set /p "WHERE=Runner folder: "
if not defined WHERE goto nowhere

:find
set "WHERE=%WHERE:"=%"
if /i "%WHERE:~-4%"==".exe" for %%F in ("%WHERE%") do set "WHERE=%%~dpF"
if "%WHERE:~-1%"=="\" set "WHERE=%WHERE:~0,-1%"

rem 1. VODKA native mods\ folder
for %%D in ("%WHERE%" "%WHERE%\bin-vodka" "%WHERE%\bin") do if exist "%%~D\vodka.exe" (
    if not exist "%%~D\mods" mkdir "%%~D\mods"
    copy /y "%SRC%" "%%~D\mods\vi-char-swap.asi" >nul || goto nocopy
    set "DONE=%%~D\mods\vi-char-swap.asi"
    set "HOW=in VODKA's mods folder"
    goto done
)
rem 2. VISE plugins\ folder
for %%D in ("%WHERE%" "%WHERE%\bin") do if exist "%%~D\vise_core.dll" (
    if not exist "%%~D\plugins" mkdir "%%~D\plugins"
    copy /y "%SRC%" "%%~D\plugins\vi-char-swap.asi" >nul || goto nocopy
    set "DONE=%%~D\plugins\vi-char-swap.asi"
    set "HOW=as a VISE plugin"
    goto done
)
rem 3. Larp More Better native mods\ folder (root has bin\larp.exe or bin\larp-*.exe)
if exist "%WHERE%\bin\larp.exe" (
    if not exist "%WHERE%\mods" mkdir "%WHERE%\mods"
    copy /y "%SRC%" "%WHERE%\mods\vi-char-swap.asi" >nul || goto nocopy
    set "DONE=%WHERE%\mods\vi-char-swap.asi"
    set "HOW=in Larp More Better's mods folder"
    goto done
)
rem 4. larp / CNF winmm.dll proxy
for %%D in ("%WHERE%" "%WHERE%\bin") do if exist "%%~D\larp.exe" (
    copy /y "%SRC%" "%%~D\winmm.dll" >nul || goto nocopy
    set "DONE=%%~D\winmm.dll"
    set "HOW=as winmm.dll next to larp.exe"
    goto done
)
rem 5. Darner mods\ folder
for %%D in ("%WHERE%" "%WHERE%\bin") do if exist "%%~D\darner.exe" (
    set "MODS=%LOCALAPPDATA%\darner\mods"
    if defined DARNER_HOME set "MODS=%DARNER_HOME%\mods"
    goto darner
)
goto nowhere

:darner
if not exist "%MODS%" mkdir "%MODS%"
copy /y "%SRC%" "%MODS%\vi-char-swap.dll" >nul || goto nocopy
set "DONE=%MODS%\vi-char-swap.dll"
set "HOW=in Darner's mods folder"
goto done

:done
echo.
echo Installed %HOW%:
echo   %DONE%
echo.
echo Launch the game and press F5 (or RB + D-Pad Right) to open the localized character menu.
echo.
pause
exit /b 0

:nofile
echo.
echo Could not find vi-char-swap.asi next to this script or in dist\.
echo Build from source with .\build-and-deploy.ps1 or download a Release ZIP first.
echo.
pause
exit /b 1

:nowhere
echo.
if defined WHERE echo No supported runner was found in: %WHERE%
if not defined WHERE echo No folder was provided.
echo Looks for vodka.exe, vise_core.dll, larp.exe, or darner.exe.
echo.
pause
exit /b 1

:nocopy
echo.
echo Could not copy the file. Close the game if it is running and try again.
echo.
pause
exit /b 1
