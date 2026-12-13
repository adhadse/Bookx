# The on-screen helper of a visible scenario run (vm.sh watch, run.py --watch), started by the runner in the desktop session.
#   powershell -File watch.ps1 DIR
# It shows the scenario name in a small always-on-top bar that takes no focus and ignores the mouse, keeps the mouse
# pointer over the window that is in front (so the browser view shows where the action is), and takes full-screen
# screenshots on request. It talks to the runner through files in DIR:
#   caption.txt   the text of the bar (re-read when it changes)
#   shot.req      a path: take a screenshot of the whole screen into it, then delete shot.req
#   stop          the runner is done: close
param([Parameter(Mandatory = $true)][string]$Dir)
$ErrorActionPreference = 'Continue'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Windows.Forms;
public class CaptionForm : Form {
    protected override bool ShowWithoutActivation { get { return true; } }
    protected override CreateParams CreateParams {
        get {
            CreateParams cp = base.CreateParams;
            // no activation, no taskbar button, mouse clicks fall through
            cp.ExStyle |= 0x08000000 | 0x00000080 | 0x00000020 | 0x00080000;
            return cp;
        }
    }
}
public static class Native {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
}
'@ -ReferencedAssemblies System.Windows.Forms, System.Drawing
[Native]::SetProcessDPIAware() | Out-Null

$form = New-Object CaptionForm
$form.FormBorderStyle = 'None'
$form.ShowInTaskbar = $false
$form.TopMost = $true
$form.StartPosition = 'Manual'
$form.BackColor = [System.Drawing.Color]::FromArgb(32, 32, 36)
$form.Opacity = 0.92
$label = New-Object System.Windows.Forms.Label
$label.ForeColor = [System.Drawing.Color]::White
$label.Font = New-Object System.Drawing.Font('Segoe UI', 13, [System.Drawing.FontStyle]::Bold)
$label.AutoSize = $true
$label.Padding = New-Object System.Windows.Forms.Padding(14, 6, 14, 6)
$label.Text = 'Bookx scenarios'
$form.Controls.Add($label)
$form.AutoSize = $true
$form.AutoSizeMode = 'GrowAndShrink'

$script:last = ''
$script:tick = 0
$captionFile = Join-Path $Dir 'caption.txt'
$shotFile = Join-Path $Dir 'shot.req'
$stopFile = Join-Path $Dir 'stop'
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 250
$timer.Add_Tick({
    $script:tick++
    if (Test-Path $stopFile) { $timer.Stop(); $form.Close(); return }
    if (Test-Path $captionFile) {
        try {
            $t = [System.IO.File]::ReadAllText($captionFile, [System.Text.Encoding]::UTF8).Trim()
            if ($t -ne $script:last) {
                $script:last = $t
                $label.Text = $t
                $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
                $form.Location = New-Object System.Drawing.Point([int](($screen.Width - $form.Width) / 2), 6)
            }
        } catch {}
    }
    if (Test-Path $shotFile) {
        try {
            $path = [System.IO.File]::ReadAllText($shotFile).Trim()
            Remove-Item $shotFile -Force
            $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
            $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
            $g = [System.Drawing.Graphics]::FromImage($bmp)
            $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
            $g.Dispose()
            $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
            $bmp.Dispose()
        } catch {}
    }
    # every second: the pointer goes to the middle of the window in front, so the viewer shows where things happen
    if ($script:tick % 4 -eq 0) {
        try {
            $h = [Native]::GetForegroundWindow()
            if ($h -ne [IntPtr]::Zero -and $h -ne $form.Handle) {
                $r = New-Object Native+RECT
                if ([Native]::GetWindowRect($h, [ref]$r) -and ($r.Right - $r.Left) -gt 200) {
                    $x = [int](($r.Left + $r.Right) / 2); $y = [int](($r.Top + $r.Bottom) / 2)
                    [System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point($x, $y)
                }
            }
        } catch {}
    }
})
$form.Add_Shown({ $timer.Start() })
[System.Windows.Forms.Application]::Run($form)
