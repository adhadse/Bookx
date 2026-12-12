# Runs once inside the VM (vm.sh setup): the bundle in C:\bookx and an embeddable Python in C:\py for the scenario runner.
$ErrorActionPreference = 'Stop'
$srv = 'http://20.20.20.1:8099'
if (Test-Path C:\bookx) { Remove-Item -Recurse -Force C:\bookx }
Invoke-WebRequest -UseBasicParsing "$srv/files/dl/bookx.zip" -OutFile C:\bookx.zip
Expand-Archive -Force C:\bookx.zip C:\bookx
Get-ChildItem C:\bookx | Select-Object -First 5 | Out-String
if (-not (Test-Path C:\py\python.exe)) {
    $py = 'https://www.python.org/ftp/python/3.12.8/python-3.12.8-embed-amd64.zip'
    Invoke-WebRequest $py -OutFile C:\py.zip
    Expand-Archive -Force C:\py.zip C:\py
}
& C:\py\python.exe -c "import tomllib, sys; print('python', sys.version)"
