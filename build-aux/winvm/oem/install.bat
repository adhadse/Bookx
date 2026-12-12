@echo off
rem First-boot script of the Bookx Windows test VM (docs/port-windows-vm.md). dockur/windows copies the folder it is
rem mounted as /oem to C:\OEM and runs this file once, after the first logon, as the automatic user.
rem It installs the job watcher: a PowerShell loop in the interactive desktop session that runs the .ps1 files the
rem host drops in the shared folder (\\host.lan\Data\jobs) and writes the output to \\host.lan\Data\results.
mkdir C:\bookx-vm 2>nul
copy /y C:\OEM\watcher.ps1 C:\bookx-vm\watcher.ps1
rem long paths and a visible desktop for screenshots
reg add "HKLM\SYSTEM\CurrentControlSet\Control\FileSystem" /v LongPathsEnabled /t REG_DWORD /d 1 /f
powercfg /change standby-timeout-ac 0
powercfg /change monitor-timeout-ac 0
reg add "HKLM\SOFTWARE\Policies\Microsoft\Windows Defender" /v DisableAntiSpyware /t REG_DWORD /d 0 /f
schtasks /create /f /tn BookxWatcher /sc onlogon /it /rl highest /tr "powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\bookx-vm\watcher.ps1"
start "" powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\bookx-vm\watcher.ps1
