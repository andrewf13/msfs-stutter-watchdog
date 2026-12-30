# Runs the built app on a real Windows PC the way someone would, with a pretend sim that stutters
# on purpose, and checks it notices. Takes about five minutes. Needs g++.
param([string]$Exe = "target/release/stutter-watchdog.exe")
$ErrorActionPreference = "Stop"
$box = Join-Path $env:TEMP "watchdog-smoke"
Remove-Item $box -Recurse -Force -ErrorAction SilentlyContinue
New-Item $box -ItemType Directory | Out-Null
Copy-Item $Exe "$box/stutter-watchdog.exe"
Copy-Item app/bin/* $box
g++ -O2 -static tools/fakesim.cpp -o "$box/FlightSimulator2024.exe" -ld3d11 -ldxgi
if ($LASTEXITCODE) { throw "fakesim didn't compile" }
Copy-Item "$box/FlightSimulator2024.exe" "$box/NoisyUpdater.exe"
Set-Location $box

# 1. Every part on its own.
$sim = Start-Process ./FlightSimulator2024.exe -ArgumentList 30 -PassThru
Start-Sleep 3
Start-Process ./stutter-watchdog.exe -ArgumentList "--check", "report.json", $sim.Id -Wait
$r = Get-Content report.json -Raw | ConvertFrom-Json
Write-Host (Get-Content report.json -Raw)
# This machine has no graphics card, so only the basic timing can work here.
$basic = $r.timer[1]
if ($basic.frames -lt 100) { throw "Only $($basic.frames) frames were timed: $($basic.stopped)" }
if ([math]::Abs($basic.last_frame[0] - $basic.clock_now) -gt 3000) { throw "The frame clock and the sample clock disagree" }
if ($r.own_name -ne "stutter-watchdog.exe") { throw "Process list misread: $($r.own_name)" }
if ($r.samples.Count -lt 11) { throw "Only $($r.samples.Count) samples" }
if (-not $r.simconnect_loads) { throw "SimConnect.dll wouldn't load" }
foreach ($g in "windows", "hardware", "programs") { if (-not $r.settings.groups.$g) { throw "No $g settings were read" } }
$sim.WaitForExit()

# 2. The whole app, through a flight. The history starts empty.
$history = "$env:LOCALAPPDATA/io.github.andrewf13.stutterwatchdog/history"
if (Test-Path $history) { throw "There's already a history here, and this test won't touch it" }
$env:WATCHDOG_TEST = "1"
$app = Start-Process ./stutter-watchdog.exe -ArgumentList "--minimized" -PassThru
Start-Sleep 5
$sim = Start-Process ./FlightSimulator2024.exe -ArgumentList 245 -PassThru
Start-Sleep 120
$app.Refresh(); $cpu = $app.TotalProcessorTime.TotalSeconds
$pm = Get-Process PresentMon; $pmCpu = $pm.TotalProcessorTime.TotalSeconds
Start-Sleep 60
$app.Refresh(); $pm.Refresh()
Write-Host ("While flying: watchdog {0:N1} MB and {1:N2}% of a core; PresentMon {2:N1} MB and {3:N2}% of a core" -f ($app.PrivateMemorySize64 / 1MB), (($app.TotalProcessorTime.TotalSeconds - $cpu) / 0.6), ($pm.PrivateMemorySize64 / 1MB), (($pm.TotalProcessorTime.TotalSeconds - $pmCpu) / 0.6))
$sim.WaitForExit()
Start-Sleep 15
if (Get-Process PresentMon -ErrorAction SilentlyContinue) { throw "PresentMon is still running after the flight" }
if (logman query -ets | Select-String StutterWatchdog) { throw "Windows is still recording after the flight" }

# 3. Open the window and take its picture.
Start-Process ./stutter-watchdog.exe
Start-Sleep 12
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
[System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
$picture.Save("$PSScriptRoot/../smoke.png")
$app.Refresh()
if ($app.HasExited) { throw "The app stopped by itself" }
if (-not $app.CloseMainWindow()) { throw "No window opened" }
Start-Sleep 15
$app.Refresh()
if ($app.HasExited) { throw "Closing the window quit the app" }
Stop-Process -Id $app.Id

$file = Get-ChildItem "$history/flights/*.json" | Select-Object -First 1
if (-not $file) { throw "The flight wasn't saved" }
$f = Get-Content $file -Raw | ConvertFrom-Json
Write-Host "Flight: $([math]::Round($f.minutes, 1)) minutes, $([math]::Round($f.fps)) fps"
$f.stutters | ForEach-Object { Write-Host ("{0,6:N1}s {1,5:N0} ms  {2}" -f $_.at, $_.ms, (($_.reasons | ForEach-Object { "$($_.cause) $($_.who)" }) -join ", ")) }
$real = @($f.stutters | Where-Object { $_.ms -ge 230 -and $_.ms -le 400 })
if ($real.Count -lt 6) { throw "Found $($real.Count) of the planned stutters" }
if (-not ($real | Where-Object { $_.reasons[0].who -eq "NoisyUpdater" })) { throw "NoisyUpdater wasn't blamed" }
if (-not ($real | Where-Object { $_.reasons[0].cause -eq "sim-processor" })) { throw "The sim wasn't blamed for its own stutters" }
if (-not (Test-Path "$history/settings-now.json")) { throw "Settings weren't recorded" }
Write-Host "All good."
