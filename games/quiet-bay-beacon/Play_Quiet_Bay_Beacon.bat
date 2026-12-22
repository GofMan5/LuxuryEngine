@echo off
cd /d "%~dp0\..\.."
start "" "%~dp0\..\..\target\release\luxury-player.exe" --project "%~dp0" --backend vulkan --quality cinematic
