# Updates a Bookx Windows build to a "new version" inside the Windows test VM (docs/port-windows-vm.md,
# docs/update-notes.md "Real systems"). The build under test must be made WITH the `update-test` feature (it skips the
# signature check when told to; the Sigstore check itself is tested against a real release on Linux and in
# crates/bookx-update). Run it with:
#
#   cp BUILD.zip ~/.cache/winvm/shared/dl/bookx-branch.zip                # the zip of a `package-native.yml` run with cargo_features=update-test
#   cp build-aux/fake-update-server.py ~/.cache/winvm/shared/dl/
#   build-aux/winvm/vm.sh run build-aux/update-tests/windows.ps1 900
#
# A fake release server runs inside the VM and serves the same zip, with a MARKER-NEW file added, as version 99.0.0.
# The build pretends to be older, finds it, downloads it, asks (the dev script answers), closes; the helper replaces the
# folder and starts the new program. The checks: the marker is in the install folder, the old folder is gone, the log says ok.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # PowerShell 5 draws a progress bar per chunk: a 90 MB download or unzip takes minutes with it
$srv = 'http://20.20.20.1:8099'
$base = 'C:\updtest'
Get-Process bookx -ErrorAction SilentlyContinue | Stop-Process -Force
Get-CimInstance Win32_Process -Filter "Name='python.exe'" | Where-Object { $_.CommandLine -like '*fake-update-server*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
if (Test-Path $base) { Remove-Item -Recurse -Force $base }
New-Item -ItemType Directory -Force $base | Out-Null
Invoke-WebRequest -UseBasicParsing "$srv/files/dl/bookx-branch.zip" -OutFile "$base\branch.zip"
Invoke-WebRequest -UseBasicParsing "$srv/files/dl/fake-update-server.py" -OutFile "$base\fake-update-server.py"
Expand-Archive -Force "$base\branch.zip" "$base\inst"
$root = "$base\inst\Bookx"
$exe = "$root\bin\bookx.exe"
if (-not (Test-Path $exe)) { throw "no Bookx\bin\bookx.exe in the zip" }
"build under test: $((Get-FileHash $exe).Hash)"

# the fake release server, in the VM (the app may only talk to 127.0.0.1 in test mode)
$env:FAKE_WINZIP = "$base\branch.zip"
$py = Start-Process -FilePath C:\py\python.exe -ArgumentList "`"$base\fake-update-server.py`"", "`"$base\port`"", "`"$base\updmock`"", 'ok', '99.0.0' -PassThru -WindowStyle Hidden
for ($i = 0; $i -lt 90 -and -not (Test-Path "$base\port"); $i++) { Start-Sleep -Seconds 1 }
$port = (Get-Content "$base\port").Trim()
"fake release server on 127.0.0.1:$port"

# the user's update state from earlier runs must not matter
Remove-Item -Recurse -Force "$env:LOCALAPPDATA\adhadse\Bookx\cache\updates" -ErrorAction SilentlyContinue

$env:BOOKX_UPDATE_AUTO = 'off'
$env:BOOKX_UPDATE_CURRENT = '0.0.1'
$env:BOOKX_UPDATE_FEED = "http://127.0.0.1:$port/latest"
$env:BOOKX_UPDATE_NO_SIGNATURE = '1'
$env:BOOKX_SECRETS = 'memory'
$env:BOOKX_NO_FORWARD = '1'
$env:BOOKX_NO_MPRIS = '1'
$env:GSK_RENDERER = 'cairo'
$env:BOOKX_LIBRARY = "$base\lib"
# the new program is started with the same environment and runs the same script again: it ends by itself ("quit")
$env:BOOKX_DEV_SCRIPT = 'wait:4000,update:check,wait:6000,update:state,update:start,wait:40000,update:state,update:answer=go,wait:60000,quit'
$p = Start-Process -FilePath $exe -PassThru -RedirectStandardError "$base\app.err" -RedirectStandardOutput "$base\app.out"
"started pid $($p.Id)"
$null = $p.WaitForExit(300000)
"first process exited: $($p.HasExited)"

$swapped = $false
for ($i = 0; $i -lt 60; $i++) {
    if ((Test-Path "$root\MARKER-NEW") -and -not (Test-Path "$root.bookx-old")) { $swapped = $true; break }
    Start-Sleep -Seconds 2
}
"--- what the app said"
Get-Content "$base\app.err" -ErrorAction SilentlyContinue | Where-Object { $_ -match 'update|panicked' } | ForEach-Object { "app| $_" }
"--- result"
"marker of the new version in the install folder: $swapped"
if (Test-Path "$root\MARKER-NEW") { "marker text: $((Get-Content "$root\MARKER-NEW") -join ' ')" }
"old folder gone: $(-not (Test-Path "$root.bookx-old"))"
$log = Get-ChildItem -Recurse "$env:LOCALAPPDATA\adhadse\Bookx\cache\updates" -Filter apply.log -ErrorAction SilentlyContinue | Select-Object -First 1
"apply.log: $(if ($log) { (Get-Content $log.FullName) -join ' / ' } else { '(none or already read by the new program)' })"
Start-Sleep -Seconds 10
"new program running: $(@(Get-Process bookx -ErrorAction SilentlyContinue).Count -gt 0)"
if (Test-Path "$root\bin\bookx-cli.exe") { "cli: $(& "$root\bin\bookx-cli.exe" --version)" }
Get-Process bookx -ErrorAction SilentlyContinue | Stop-Process -Force
Stop-Process -Id $py.Id -Force -ErrorAction SilentlyContinue
if ($swapped) { "RESULT PASS" } else { "RESULT FAIL"; exit 1 }
