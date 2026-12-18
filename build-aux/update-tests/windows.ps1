# Updates a Bookx Windows build to the REAL latest release inside the Windows test VM (docs/port-windows-vm.md,
# docs/update-notes.md "Real systems"). Run it with:
#
#   cp BUILD.zip ~/.cache/winvm/dl/bookx-branch.zip          # the build under test (the release or CI zip, folder Bookx\)
#   build-aux/winvm/vm.sh run build-aux/update-tests/windows.ps1 900
#
# The build under test pretends to be older (BOOKX_UPDATE_CURRENT), finds the newest release on GitHub, downloads and
# verifies it (Sigstore), asks (the dev script answers), closes, and the helper replaces the folder and starts the
# new program. The check is the hash of bin\bookx.exe against the one in the real release zip.
$ErrorActionPreference = 'Stop'
$srv = 'http://20.20.20.1:8099'
$base = 'C:\updtest'
Get-Process bookx -ErrorAction SilentlyContinue | Stop-Process -Force
if (Test-Path $base) { Remove-Item -Recurse -Force $base }
New-Item -ItemType Directory -Force $base | Out-Null
Invoke-WebRequest -UseBasicParsing "$srv/files/dl/bookx-branch.zip" -OutFile "$base\branch.zip"
Expand-Archive -Force "$base\branch.zip" "$base\inst"
$root = "$base\inst\Bookx"
$exe = "$root\bin\bookx.exe"
if (-not (Test-Path $exe)) { throw "no Bookx\bin\bookx.exe in the zip" }
$before = (Get-FileHash $exe).Hash
"build under test: $before"

# what the real latest release holds, for the comparison
$rel = Invoke-RestMethod -UseBasicParsing 'https://api.github.com/repos/adhadse/Bookx/releases/latest'
$ver = $rel.tag_name.TrimStart('v')
"latest release: $($rel.tag_name)"
Invoke-WebRequest -UseBasicParsing "https://github.com/adhadse/Bookx/releases/download/$($rel.tag_name)/bookx-$ver-windows-x64.zip" -OutFile "$base\real.zip"
Expand-Archive -Force "$base\real.zip" "$base\real"
$want = (Get-FileHash "$base\real\Bookx\bin\bookx.exe").Hash
"real release bookx.exe: $want"
if ($want -eq $before) { throw "the build under test IS the release: nothing to test" }

# the user's update state from earlier runs must not matter
Remove-Item -Recurse -Force "$env:LOCALAPPDATA\adhadse\Bookx\cache\updates" -ErrorAction SilentlyContinue

$env:BOOKX_UPDATE_AUTO = 'off'
$env:BOOKX_UPDATE_CURRENT = '0.0.1'
$env:BOOKX_SECRETS = 'memory'
$env:BOOKX_NO_FORWARD = '1'
$env:BOOKX_NO_MPRIS = '1'
$env:GSK_RENDERER = 'cairo'
$env:BOOKX_LIBRARY = "$base\lib"
$env:BOOKX_DEV_SCRIPT = 'wait:4000,update:check,wait:8000,update:state,update:start,wait:150000,update:state,update:answer=go,wait:60000,quit'
$p = Start-Process -FilePath $exe -PassThru -RedirectStandardError "$base\app.err" -RedirectStandardOutput "$base\app.out"
"started pid $($p.Id)"
# the app closes itself after the answer: the helper replaces the folder
$null = $p.WaitForExit(420000)
"first process exited: $($p.HasExited)"

$swapped = $false
for ($i = 0; $i -lt 60; $i++) {
    if ((Test-Path $exe) -and ((Get-FileHash $exe -ErrorAction SilentlyContinue).Hash -eq $want) -and -not (Test-Path "$root.bookx-old")) { $swapped = $true; break }
    Start-Sleep -Seconds 2
}
"--- what the app said"
Get-Content "$base\app.err" -ErrorAction SilentlyContinue | Where-Object { $_ -match 'update|panicked' } | ForEach-Object { "app| $_" }
"--- result"
"program replaced by the release's: $swapped"
"old folder gone: $(-not (Test-Path "$root.bookx-old"))"
$log = Get-ChildItem -Recurse "$env:LOCALAPPDATA\adhadse\Bookx\cache\updates" -Filter apply.log -ErrorAction SilentlyContinue | Select-Object -First 1
"apply.log: $(if ($log) { (Get-Content $log.FullName) -join ' / ' } else { '(none)' })"
Start-Sleep -Seconds 8
"new program running: $(@(Get-Process bookx -ErrorAction SilentlyContinue).Count -gt 0)"
if (Test-Path "$root\bin\bookx-cli.exe") { "cli: $(& "$root\bin\bookx-cli.exe" --version)" }
Get-Process bookx -ErrorAction SilentlyContinue | Stop-Process -Force
if ($swapped) { "RESULT PASS" } else { "RESULT FAIL"; exit 1 }
