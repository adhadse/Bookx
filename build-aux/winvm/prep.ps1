# vm.sh prep: quiet the desktop for screenshots and a visible run: no OneDrive pop-ups, no notifications, no sleep or screen saver.
$ErrorActionPreference = 'Continue'
Stop-Process -Name OneDrive -Force -ErrorAction SilentlyContinue
New-Item -Path 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\OneDrive' -Force -ErrorAction SilentlyContinue | Out-Null
Set-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\OneDrive' DisableFileSyncNGSC 1 -Type DWord
Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' OneDrive -ErrorAction SilentlyContinue
New-Item -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\PushNotifications' -Force -ErrorAction SilentlyContinue | Out-Null
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\PushNotifications' ToastEnabled 0 -Type DWord
New-Item -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings' -Force -ErrorAction SilentlyContinue | Out-Null
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings' NOC_GLOBAL_SETTING_ALLOW_TOASTS_ABOVE_LOCK 0 -Type DWord -ErrorAction SilentlyContinue
Set-ItemProperty 'HKCU:\Control Panel\Desktop' ScreenSaveActive 0 -ErrorAction SilentlyContinue
powercfg /change monitor-timeout-ac 0 | Out-Null
powercfg /change standby-timeout-ac 0 | Out-Null
'prepared: OneDrive off, toasts off, no sleep'
