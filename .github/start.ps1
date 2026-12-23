# Start the exe like somebody would, and keep a picture of the screen in
# window.png.
$ErrorActionPreference = 'Stop'
$exe = "$PWD\dist\Laxy.Toolbox.exe"
$test = Start-Process $exe '--selftest' -Wait -PassThru -RedirectStandardOutput selftest.txt
Get-Content selftest.txt
if ($test.ExitCode -ne 0) { throw 'The tools inside the exe do not work.' }

$app = Start-Process $exe -PassThru -RedirectStandardError errors.txt
Start-Sleep 20
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$picture = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
[System.Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
$picture.Save("$PWD\window.png")
$app.Refresh()
$gone = $app.HasExited
if (-not $gone) { Stop-Process $app }
Start-Sleep 1
Get-Content errors.txt
$log = "$env:LOCALAPPDATA\LaxyCompressor\errors.log"
if (Test-Path $log) { Get-Content $log }
# A message box about an error looks like an open window, but says it here too.
if ($gone -or (Test-Path $log) -or (Get-Item errors.txt).Length -gt 0) { throw 'The window did not open.' }
