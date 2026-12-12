# Runs the scenarios inside the VM. Arguments through $env:... are written by vm.sh into the head of this file.
$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
$env:PYTHONIOENCODING = 'utf-8'
$srv = 'http://20.20.20.1:8099'
$root = 'C:\bookx-vm\repo'
if (Test-Path $root) { Remove-Item -Recurse -Force $root }
New-Item -ItemType Directory -Force $root | Out-Null
Invoke-WebRequest -UseBasicParsing "$srv/files/repo.zip" -OutFile C:\bookx-vm\repo.zip
Expand-Archive -Force C:\bookx-vm\repo.zip $root
$bundle = Get-ChildItem C:\bookx -Directory | Select-Object -First 1
$exe = if (Test-Path "C:\bookx\bin\bookx.exe") { "C:\bookx\bin\bookx.exe" } else { "$($bundle.FullName)\bin\bookx.exe" }
$cli = $exe -replace 'bookx.exe$', 'bookx-cli.exe'
$work = 'C:\bookx-vm\work'
$out = 'C:\bookx-vm\out'
Remove-Item -Recurse -Force $out, $work -ErrorAction SilentlyContinue
$args2 = @("$root\build-aux\ports-scenarios\run.py", '--exe', $exe, '--cli', $cli, '--work', $work, '--out', $out, '--wipe-profile') + $RUNNER_ARGS
& C:\py\python.exe @args2
$rc = $LASTEXITCODE
Compress-Archive -Force -Path "$out\*" -DestinationPath C:\bookx-vm\out.zip
Invoke-RestMethod -Method Put -Uri "$srv/upload/out.zip" -InFile C:\bookx-vm\out.zip | Out-Null
exit $rc
