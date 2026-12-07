param(
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Output,
    [switch]$ProbeOnly
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$app = Join-Path $Root 'app/Enquadre.exe'
$env:ENQUADRE_BENCH_PROCESS_DIRECTORY = Split-Path -Parent $app
$env:ENQUADRE_BENCH_COMPOSED_EDITOR_PIXELS = '1'
$capture = Join-Path $Root 'capture-latency.exe'
$editor = Join-Path $Root 'editor-process-observer.exe'
if (Test-Path $Output) { throw 'Refusing to overwrite an existing run' }
if (Get-Process Enquadre -ErrorAction SilentlyContinue) { throw 'Enquadre is already running' }
New-Item -ItemType Directory $Output | Out-Null
$env:ENQUADRE_SETTINGS_DIR = Join-Path $Output 'settings'
New-Item -ItemType Directory $env:ENQUADRE_SETTINGS_DIR | Out-Null
$keys = 'ctrl+shift+f10'
# Use a benchmark-only binding so the owner's screenshot shortcuts stay registered.
Set-Content (Join-Path $env:ENQUADRE_SETTINGS_DIR 'settings.txt') @('onboarded on', 'shortcut 6 121')
$expected = @(Get-Content (Join-Path $Root 'display-pin.tsv') | Select-Object -Skip 1)
function Confirm-Display {
    $audit = @(& (Join-Path $Root 'yoga-display-audit.exe'))
    if ($audit[0] -notlike "session*`tDefault") { throw 'The active Yoga desktop is not Default' }
    $topology = @($audit | Select-Object -Skip 1)
    if ($LASTEXITCODE -or !$topology.Count -or (Compare-Object $expected $topology -CaseSensitive)) {
        throw 'Yoga display no longer matches the qualified console output'
    }
    return $topology
}
$display = @(Confirm-Display)
$monitor = @($display | Where-Object { $_ -like "monitor`t*" })
$dpi = @($display | Where-Object { $_ -like "dpi`t*" })
if ($monitor.Count -ne 1 -or $dpi.Count -ne 1) { throw 'Expected one pinned display and DPI' }
$size = $monitor[0].Split("`t")[4].Split('x')
$scale = [int]$dpi[0].Split("`t")[2] / 96.0
# The harness releases at 60% of the screen. Edit is the rightmost button
# under the selection, 32 logical pixels left and 28 pixels below that point.
$editX = [math]::Floor(0.6 * [int]$size[0] - 32 * $scale)
$editY = [math]::Floor(0.6 * [int]$size[1] + 28 * $scale)
$environment = [ordered]@{
    os = (Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, BuildNumber)
    cpu = (Get-CimInstance Win32_Processor | Select-Object Name, NumberOfLogicalProcessors)
    memory = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
    display = $display
    desktop = 'Default console with existing owner apps preserved'
    gpu = Get-CimInstance Win32_VideoController | Select-Object Name, DriverVersion
    hashes = @($app, $capture, $editor, (Join-Path $Root 'editor-fixture.exe')) | ForEach-Object { Get-FileHash $_ | Select-Object Path, Hash }
}
$environment | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $Output 'environment.json')

Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class BenchmarkTray {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindow(string cls, string name);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string name);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    public static uint Owner() {
        var tray = FindWindow("Shell_TrayWnd", null);
        if (tray == IntPtr.Zero ||
            FindWindowEx(tray, IntPtr.Zero, "TrayNotifyWnd", null) == IntPtr.Zero) return 0;
        uint pid;
        GetWindowThreadProcessId(tray, out pid);
        return pid;
    }
}
'@

function Stop-App {
    $cleanupUntil = [DateTime]::UtcNow.AddSeconds(5)
    do {
        $owned = @(Get-Process Enquadre -ErrorAction SilentlyContinue | Where-Object Path -eq $app)
        if (!$owned.Count) { return }
        $owned | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $cleanupUntil)
    if (Get-Process Enquadre -ErrorAction SilentlyContinue | Where-Object Path -eq $app) {
        throw 'Task app survived cleanup'
    }
}

function Start-App {
    Confirm-Display | Out-Null
    $resident = Start-Process -FilePath $app -WorkingDirectory (Split-Path $app) -WindowStyle Hidden -PassThru
    Start-Sleep 20
    $resident.Refresh()
    if ($resident.HasExited) { throw "Task app exited at startup ($($resident.ExitCode))" }
    $resident | Select-Object Id, MainWindowHandle, MainWindowTitle |
        ConvertTo-Json -Compress | Add-Content (Join-Path $Output 'startup.jsonl')
}

function Measure-Capture([int]$Count, [string]$Name, [string]$Chord = $keys) {
    $lines = @(& $capture pattern $Chord $Count 1500 2> (Join-Path $Output "$Name-stderr.txt"))
    $code = $LASTEXITCODE
    $lines | Set-Content (Join-Path $Output "$Name.jsonl")
    $rows = @($lines | ForEach-Object { $_ | ConvertFrom-Json })
    if ($code -or $rows.Count -ne $Count) { throw "$Name incomplete" }
    if ($Chord -eq 'selftest') {
        if (@($rows | Where-Object { $_.selftest_frozen -le 0 }).Count) { throw 'Fixture did not freeze' }
    } elseif (@($rows | Where-Object { $_.frozen -le 0 -or $_.closed -ne 'escape' -or $_.top -notmatch '^Enquadre.exe/' }).Count) {
        throw "$Name failed content or closure checks"
    }
}

function Measure-Editor([int]$Count, [string]$Name) {
    $fixtureOutput = Join-Path $Output "$Name-fixture.txt"
    $fixture = Start-Process (Join-Path $Root 'editor-fixture.exe') -WindowStyle Hidden -PassThru -RedirectStandardOutput $fixtureOutput
    try {
        $readyBy = [DateTime]::UtcNow.AddSeconds(5)
        do {
            $fixture.Refresh()
            if ($fixture.HasExited) { throw "Editor fixture exited ($($fixture.ExitCode))" }
            $proof = Get-Content $fixtureOutput -ErrorAction SilentlyContinue
            if ($proof -match "^\d+ $($size[0]) $($size[1])$") { break }
            Start-Sleep -Milliseconds 100
        } while ([DateTime]::UtcNow -lt $readyBy)
        if ($proof -notmatch "^\d+ $($size[0]) $($size[1])$") { throw 'Editor fixture did not cover the pinned output' }
        Confirm-Display | Out-Null
        $observerErrorPreference = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        try {
            $lines = @(& $editor editor $keys $Count 'Enquadre.exe' "click@$editX/$editY" 'editor=Enquadre.exe' 2> (Join-Path $Output "$Name-stderr.txt"))
            $code = $LASTEXITCODE
        } finally { $ErrorActionPreference = $observerErrorPreference }
        $lines | Set-Content (Join-Path $Output "$Name.jsonl")
        if ($fixture.HasExited) { throw 'Editor fixture exited during measurement' }
        $rows = @($lines | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $null -ne $_.editor_mb })
        if ($code -or $rows.Count -ne $Count -or @($rows | Where-Object { !$_.closed -or !$_.content_checked -or $_.ms -le 0 }).Count) {
            throw "$Name incomplete or editor failed to close"
        }
    } finally {
        if (!$fixture.HasExited) { Stop-Process -InputObject $fixture -Force }
        $fixture.WaitForExit(3000) | Out-Null
        if (!$fixture.HasExited) { throw 'Editor fixture survived cleanup' }
    }
}

$original = @(Get-Process explorer,ShareX -ErrorAction SilentlyContinue | Select-Object Id,Path)
if (!$original.Count -or ![BenchmarkTray]::Owner()) { throw 'Default tray is not available' }
try {
    Measure-Capture 3 'selftest' 'selftest'
    Start-App
    Measure-Capture 1 'capture-proof'
    Measure-Editor 1 'editor-proof'
    Stop-App
    if ($ProbeOnly) {
        Confirm-Display | Out-Null
        Set-Content (Join-Path $Output 'probe-complete.txt') ([DateTime]::UtcNow.ToString('o'))
        return
    }
    Start-App
    Start-Sleep 180
    $idle = @(for ($i = 0; $i -lt 12; $i++) {
        $ids = @(Get-Process Enquadre -ErrorAction Stop | Where-Object Path -eq $app | ForEach-Object Id)
        if (!$ids.Count) { throw 'App absent during memory sampling' }
        $bytes = (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process |
            Where-Object { $ids -contains $_.IDProcess } | Measure-Object WorkingSetPrivate -Sum).Sum
        [pscustomobject]@{run=$i; processes=$ids.Count; mib=[math]::Round($bytes / 1MB, 3)}
        Start-Sleep 5
    })
    $idle | ConvertTo-Json | Set-Content (Join-Path $Output 'idle.json')
    Measure-Capture 21 'capture'
    Confirm-Display | Out-Null
    Stop-App
    Start-App
    Measure-Editor 11 'editor'
    Confirm-Display | Out-Null
    Set-Content (Join-Path $Output 'complete.txt') ([DateTime]::UtcNow.ToString('o'))
} catch {
    $_ | Out-String | Set-Content (Join-Path $Output 'trial-error.txt')
    throw
} finally {
    Stop-App
    foreach ($process in $original) {
        $current = Get-Process -Id $process.Id -ErrorAction SilentlyContinue
        if (!$current -or $current.Path -ne $process.Path) { throw 'An original operator process changed' }
    }
    Confirm-Display | Out-Null
    Set-Content (Join-Path $Output 'cleanup.txt') 'Owned app stopped, Default console and original process identities verified.'
}
