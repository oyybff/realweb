@echo off
chcp 65001 >nul
cd /d "%~dp0"
py -3 "生成快速访问.py"
if errorlevel 1 pause
pause
