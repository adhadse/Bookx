# Job watcher of the Bookx Windows test VM (docs/port-windows-vm.md). Runs in the logged-on desktop session so GUI
# programs get a real window station. It polls the job server in the container (build-aux/winvm/jobd.py, the gateway
# 20.20.20.1) over HTTP; host side: build-aux/winvm/vm.sh run NAME.ps1
$server = 'http://20.20.20.1:8099'
$ErrorActionPreference = 'Continue'
while ($true) {
    try {
        $r = Invoke-WebRequest -UseBasicParsing -Uri "$server/next" -TimeoutSec 15
        if ($r.StatusCode -eq 200) {
            $name = $r.Headers['X-Job']
            if ($name -is [array]) { $name = $name[0] }
            $local = Join-Path $env:TEMP "job-$name.ps1"
            $out = Join-Path $env:TEMP "job-$name.out"
            [IO.File]::WriteAllBytes($local, $r.Content)
            # not -Wait: that waits for every descendant too, and a program a job left running would block the queue
            $p = Start-Process -FilePath powershell.exe -WindowStyle Hidden -PassThru `
                -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', "[Console]::OutputEncoding = [Text.Encoding]::UTF8; & '$local' *>&1 | Out-File -Encoding utf8 -FilePath '$out'; exit `$LASTEXITCODE"
            $p.WaitForExit()
            Invoke-WebRequest -UseBasicParsing -Method Post -Uri "$server/done/${name}?code=$($p.ExitCode)" -InFile $out -TimeoutSec 60 | Out-Null
            continue
        }
    } catch { }
    Start-Sleep -Milliseconds 500
}
