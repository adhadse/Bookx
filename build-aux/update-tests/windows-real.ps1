# Updates the REAL, signed Bookx Windows release to the newest real release inside the Windows test VM
# (docs/port-windows-vm.md, docs/update-verification.md). No fake server, no signature skipping: the release build
# pretends to be 0.0.1 (BOOKX_UPDATE_CURRENT, allowed in every build), finds the newest release on GitHub through the real
# redirect, verifies the Sigstore signature of SHA256SUMS and the zip's hash, downloads, asks (the dev script answers),
# closes; the new program swaps the folder and starts again. Run it with:
#
#   cp bookx-X.Y.Z-windows-x64.zip ~/.cache/winvm/shared/dl/bookx-release.zip
#   build-aux/winvm/vm.sh run build-aux/update-tests/windows-real.ps1 900
#
# The checks: a marker file planted in the old install folder is gone (the folder was replaced), the old folder was
# removed, apply.log says ok, the new program runs, and the update log shows no signature error.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$srv = 'http://20.20.20.1:8099'
$base = 'C:\updreal'
Get-Process bookx -ErrorAction SilentlyContinue | Stop-Process -Force
if (Test-Path $base) { Remove-Item -Recurse -Force $base }
New-Item -ItemType Directory -Force $base | Out-Null
Invoke-WebRequest -UseBasicParsing "$srv/files/dl/bookx-release.zip" -OutFile "$base\release.zip"
Expand-Archive -Force "$base\release.zip" "$base\inst"
$root = "$base\inst\Bookx"
$exe = "$root\bin\bookx.exe"
if (-not (Test-Path $exe)) { throw "no Bookx\bin\bookx.exe in the zip" }
"release build under test: $((Get-FileHash $exe).Hash)"
Set-Content "$root\MARKER-OLD" 'the folder of the version that was running'

Remove-Item -Recurse -Force "$env:LOCALAPPDATA\adhadse\Bookx\cache\updates" -ErrorAction SilentlyContinue
$env:BOOKX_UPDATE_AUTO = 'off'
$env:BOOKX_UPDATE_CURRENT = '0.0.1'
Remove-Item Env:BOOKX_UPDATE_FEED -ErrorAction SilentlyContinue
Remove-Item Env:BOOKX_UPDATE_NO_SIGNATURE -ErrorAction SilentlyContinue
$env:BOOKX_SECRETS = 'memory'
$env:BOOKX_NO_FORWARD = '1'
$env:BOOKX_NO_MPRIS = '1'
$env:GSK_RENDERER = 'cairo'
$env:BOOKX_LIBRARY = "$base\lib"
$env:BOOKX_DEV_SCRIPT = 'wait:4000,update:check,wait:15000,update:state,update:start,wait:90000,update:state,update:answer=go,wait:60000,quit'
$p = Start-Process -FilePath $exe -PassThru -RedirectStandardError "$base\app.err" -RedirectStandardOutput "$base\app.out"
"started pid $($p.Id)"
$null = $p.WaitForExit(400000)
"first process exited: $($p.HasExited)"

$swapped = $false
for ($i = 0; $i -lt 60; $i++) {
    if (-not (Test-Path "$root\MARKER-OLD") -and (Test-Path $exe) -and -not (Test-Path "$root.bookx-old")) { $swapped = $true; break }
    Start-Sleep -Seconds 2
}
"--- what the app said"
Get-Content "$base\app.err" -ErrorAction SilentlyContinue | Where-Object { $_ -match 'update|panicked|signature' } | ForEach-Object { "app| $_" }
"--- result"
"old folder replaced (marker gone, program present, old folder removed): $swapped"
$log = Get-ChildItem -Recurse "$env:LOCALAPPDATA\adhadse\Bookx\cache\updates" -Filter apply.log -ErrorAction SilentlyContinue | Select-Object -First 1
"apply.log: $(if ($log) { (Get-Content $log.FullName) -join ' / ' } else { '(none or already read by the new program)' })"
Start-Sleep -Seconds 10
"new program running: $(@(Get-Process bookx -ErrorAction SilentlyContinue).Count -gt 0)"
if (Test-Path "$root\bin\bookx-cli.exe") { "cli: $(& "$root\bin\bookx-cli.exe" --version)" }
Get-Process bookx -ErrorAction SilentlyContinue | Stop-Process -Force
if ($swapped) { "RESULT PASS" } else { "RESULT FAIL"; exit 1 }
