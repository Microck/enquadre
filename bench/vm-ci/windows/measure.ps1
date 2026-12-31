param(
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Output,
    [switch]$ProbeOnly
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$tool = Get-Content (Join-Path $Root 'tool.json') -Raw | ConvertFrom-Json
$installDir = if ($tool.PSObject.Properties['install_dir'] -and $tool.install_dir) { $tool.install_dir } else { Join-Path $Root 'app' }
$app = Join-Path $installDir $tool.executable
$appRoot = (Resolve-Path $installDir).Path + [IO.Path]::DirectorySeparatorChar
$processNames = @($tool.processes | ForEach-Object {[IO.Path]::GetFileNameWithoutExtension($_)})
function Get-OwnedApps {
    @(Get-Process -Name $processNames -ErrorAction SilentlyContinue | Where-Object {
        $_.Path -and $_.Path.StartsWith($appRoot,[StringComparison]::OrdinalIgnoreCase)
    })
}
$env:ENQUADRE_BENCH_PROCESS_DIRECTORY = $installDir
$env:ENQUADRE_BENCH_COMPOSED_EDITOR_PIXELS = '1'
$env:ENQUADRE_BENCH_TRACE = "1"
$capture = Join-Path $Root 'capture-latency.exe'
$editor = $capture
if (Test-Path $Output) { throw 'Refusing to overwrite an existing run' }
if (Get-OwnedApps) { throw 'A task app is already running' }
if ((Get-FileHash $app).Hash -ne $tool.executable_sha256) { throw 'Executable hash mismatch' }
New-Item -ItemType Directory $Output | Out-Null
$keys = $tool.shortcut
$expected = @(Get-Content (Join-Path $Root 'display-pin.tsv') | Select-Object -Skip 1)
function Confirm-Display {
    $audit = @(& (Join-Path $Root 'display-audit.exe'))
    if ($audit[0] -notlike "session*`tDefault") { throw 'The active GitHub desktop is not Default' }
    $topology = @($audit | Select-Object -Skip 1)
    if ($LASTEXITCODE -or !$topology.Count -or (Compare-Object $expected $topology -CaseSensitive)) {
        throw 'GitHub display no longer matches the qualified output'
    }
    return $topology
}
$display = @(Confirm-Display)
$monitor = @($display | Where-Object { $_ -like "monitor`t*" })
$dpi = @($display | Where-Object { $_ -like "dpi`t*" })
if ($monitor.Count -ne 1 -or $dpi.Count -ne 1) { throw 'Expected one pinned display and DPI' }
$size = $monitor[0].Split("`t")[4].Split('x')
$environment = [ordered]@{
    os = (Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, BuildNumber)
    cpu = (Get-CimInstance Win32_Processor | Select-Object Name, NumberOfLogicalProcessors)
    memory = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
    display = $display
    desktop = 'Default console'
    gpu = Get-CimInstance Win32_VideoController | Select-Object Name, DriverVersion
    hashes = @($app, $capture, (Join-Path $Root 'editor-fixture.exe')) | ForEach-Object { Get-FileHash $_ | Select-Object Path, Hash }
}
$environment | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $Output 'environment.json')
& "$PSScriptRoot/runner-environment.ps1" -Output $Output

Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class BenchmarkTray {
    [DllImport("kernel32.dll", SetLastError=true)]
    public static extern bool IsWow64Process2(IntPtr process, out ushort machine, out ushort nativeMachine);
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
        $owned = @(Get-OwnedApps)
        if (!$owned.Count) { return }
        $owned | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $cleanupUntil)
    if (Get-OwnedApps) {
        throw 'Task app survived cleanup'
    }
}

function Start-App {
    Confirm-Display | Out-Null
    $launch = if ($tool.name -eq 'Lightshot') {Join-Path $installDir 'Lightshot.exe'} else {$app}
    $start = @{FilePath=$launch; WorkingDirectory=$installDir; WindowStyle=$tool.window_style; PassThru=$true}
    if ($tool.name -like 'ShareX*') {$start.ArgumentList=@('-portable','-multi','-silent','-nohotkeys')}
    if ($tool.name -eq 'PicPick') {$start.ArgumentList=@('/startup')}
    $resident = Start-Process @start
    Start-Sleep 20
    if ($tool.name -eq 'PicPick') {
        $readyBy=[DateTime]::UtcNow.AddSeconds(130)
        $done='^\S+ \['+$resident.Id+'\] WMInitHotkey: done, startup complete'
        do {
            $resident.Refresh()
            if ($resident.HasExited) { throw 'PicPick exited before hotkey initialization' }
            $startupLog=@(Get-Content (Join-Path (Split-Path $app) 'session.log') -Tail 30 -ErrorAction SilentlyContinue)
            if ($startupLog -match $done) { break }
            Start-Sleep 2
        } while ([DateTime]::UtcNow -lt $readyBy)
        $startupLog | Set-Content (Join-Path $Output 'picpick-startup.txt')
        if (!($startupLog -match $done)) { throw 'PicPick did not finish hotkey initialization' }
    }
    $resident.Refresh()
    if (!(Get-OwnedApps)) { throw "Task app absent after startup ($($resident.ExitCode))" }
    $architectures=@(Get-OwnedApps | ForEach-Object {
        [ushort]$machine=0; [ushort]$nativeMachine=0
        if (![BenchmarkTray]::IsWow64Process2($_.Handle,[ref]$machine,[ref]$nativeMachine)) { throw 'Process architecture query failed' }
        [ordered]@{pid=$_.Id;name=$_.ProcessName;process_machine=$machine;native_machine=$nativeMachine}
    })
    $architectures | ConvertTo-Json | Set-Content (Join-Path $Output 'process-architectures.json')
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
    } elseif (@($rows | Where-Object { $_.frozen -le 0 -or $_.closed -notin $(if ($tool.name -in 'Snipaste','PixPin') {@('escape','confirmed')} elseif ($tool.name -eq 'Flameshot') {@('escape','posted-escape')} else {@('escape')}) -or $_.top -notmatch ('^' + [regex]::Escape([IO.Path]::GetFileName($app)) + '/') }).Count) {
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
            $arguments = @('editor',$keys,$Count,($tool.processes -join ','),$tool.editor_step)
            if ($tool.on_close) {$arguments += $tool.on_close}
            if ($tool.editor_step -ne 'overlay') {$arguments += ('editor=' + ($tool.processes -join ','))}
            $lines = @(& $editor @arguments 2> (Join-Path $Output "$Name-stderr.txt"))
            $code = $LASTEXITCODE
        } finally { $ErrorActionPreference = $observerErrorPreference }
        $lines | Set-Content (Join-Path $Output "$Name.jsonl")
        if ($fixture.HasExited) { throw 'Editor fixture exited during measurement' }
        $rows = @($lines | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $null -ne $_.editor_mb })
        if ($code -or $rows.Count -ne $Count -or @($rows | Where-Object { !$_.closed -or ($tool.editor_step -ne 'overlay' -and (!$_.content_checked -or $_.ms -le 0)) }).Count) {
            throw "$Name incomplete or editor failed to close"
        }
    } finally {
        if (!$fixture.HasExited) { Stop-Process -InputObject $fixture -Force }
        $fixture.WaitForExit(3000) | Out-Null
        if (!$fixture.HasExited) { throw 'Editor fixture survived cleanup' }
    }
}

$original = @(Get-Process explorer -ErrorAction SilentlyContinue | Select-Object Id,Path)
if (!$original.Count -or ![BenchmarkTray]::Owner()) { throw 'Default tray is not available' }
& (Join-Path $PSScriptRoot 'configure.ps1') -Root $Root -Tool $tool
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
        $ids = @(Get-OwnedApps | ForEach-Object Id)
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

