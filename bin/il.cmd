@echo off
setlocal
if exist "%LOCALAPPDATA%\il\node\node.exe" set "PATH=%LOCALAPPDATA%\il\node;%PATH%"
node "%~dp0il" %* & exit /b
