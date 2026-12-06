@echo off
setlocal
set "ROOT=%~dp0"
set "EXE=%ROOT%target\release\mailbox-app.exe"
set "WORKDIR=%ROOT%target\release"

if exist "%EXE%" (
  start "" /D "%WORKDIR%" "%EXE%"
  exit /b 0
)

powershell -NoProfile -ExecutionPolicy Bypass -File "%ROOT%scripts\start_mailbox.ps1"
exit /b %ERRORLEVEL%