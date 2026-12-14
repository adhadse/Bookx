# Dumps the UI Automation tree of a running Bookx window (what Narrator and NVDA can see): the evidence for
# docs/port-windows-a11y.md. Usage (inside the VM, desktop session): uia-dump.ps1 [-Exe C:\bookx\Bookx\bin\bookx.exe] [-A11y 1] [-Seconds 8]
param([string]$Exe = 'C:\bookx\Bookx\bin\bookx.exe', [string]$A11y = '', [int]$Seconds = 8, [int]$Max = 60)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$work = Join-Path $env:TEMP ('uia-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $work | Out-Null
$env:BOOKX_LIBRARY = "$work\lib"; $env:BOOKX_NO_FORWARD = '1'; $env:BOOKX_SECRETS = 'memory'
if ($A11y) { $env:BOOKX_WIN_A11Y = $A11y } else { Remove-Item Env:BOOKX_WIN_A11Y -ErrorAction SilentlyContinue }
$p = Start-Process $Exe -PassThru
Start-Sleep -Seconds $Seconds
$cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $p.Id)
$wins = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
"process $($p.Id), top-level UIA elements: $($wins.Count)"
foreach ($w in $wins) {
    "WINDOW name='$($w.Current.Name)' class='$($w.Current.ClassName)' type=$($w.Current.ControlType.ProgrammaticName)"
    $all = $w.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    "  descendants: $($all.Count)"
    $n = 0
    foreach ($e in $all) { if ($n++ -ge $Max) { break }; "  - $($e.Current.ControlType.ProgrammaticName) name='$($e.Current.Name)' class='$($e.Current.ClassName)'" }
}
Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
