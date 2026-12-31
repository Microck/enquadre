# Benchmarks screenshot tools on Windows: idle memory and shortcut-to-capture-screen latency.
# Runs in the interactive desktop session (the latency tool needs the real display and input).
#
#   powershell -File bench\windows.ps1 -Pattern -Tools <dir> -Latency <enquadre-bench-latency.exe> -Out <results.json>
#
# Each tool starts alone, with its default settings and default shortcut, from a portable copy in
# <dir> (Lightshot from where it is installed). After 200 s (20 s to start, 180 s idle), its
# memory is sampled every 5 s for 60 s (Task Manager's "Memory" column: the private working set,
# summed over its processes). Then the latency tool presses its shortcut 21 times. The tool is
# stopped before the next one starts, so no two tools hold the same shortcut.
#
# With -Editor, it measures each tool's editor instead (the tools with a separate editor): the time
# from asking for it after a capture to the editor on screen, and the memory with it open (see the
# latency tool's `editor` mode). ShareX and Greenshot only open their editor after a capture when
# set to, so their portable copies are set to open it and nothing else; enquadre opens it from the
# Edit button on its capture screen. Flameshot and Lightshot draw on the capture screen itself, so
# for them only the memory with a region selected is read.
#
# Use -Pattern for verified capture timing. The observer must confirm the same frozen marker
# under the tool's window twice. The median covers all presses after the first. Without
# -Pattern the script only diagnoses window appearance. Neither mode qualifies a release.
param([string]$Tools, [string]$Latency, [string]$Out, [int]$Idle = 180, [int]$Runs = 21, [string[]]$Only, [string]$LightshotKeys = 'snapshot', [switch]$Editor, [switch]$Pattern)
$ErrorActionPreference = 'Stop'

$settings = Join-Path $env:TEMP 'enquadre-bench-settings'
New-Item -ItemType Directory -Force $settings | Out-Null
Set-Content (Join-Path $settings 'settings.txt') 'onboarded on'

# Lightshot as installed: the launcher its startup entry runs (it starts the versioned exe).
# Its shortcut is Print Screen on a fresh install; -LightshotKeys names another binding (a tool's
# shortcut does not change its timing).
# Timed editors all start on left-button release. For the 1920x1080 fixture,
# (1120,676) is inside Enquadre's Edit button under the selected region.
$suite = @(
  @{ Name = 'enquadre';  Exe = "$Tools\enquadre\Enquadre.exe"; Procs = @('Enquadre'); Keys = 'ctrl+snapshot'; Env = @{ ENQUADRE_SETTINGS_DIR = $settings }; Then = 'click@1120/676' },
  # On Windows on Arm: the native Arm64 build (the row above runs the x64 release under emulation).
  @{ Name = 'enquadre Arm64'; Exe = "$Tools\enquadre-arm64\Enquadre.exe"; Procs = @('Enquadre'); Keys = 'ctrl+snapshot'; Env = @{ ENQUADRE_SETTINGS_DIR = $settings }; Then = 'click@1120/676' },
  @{ Name = 'ShareX';    Exe = "$Tools\ShareX\ShareX.exe"; Args = '-silent'; Procs = @('ShareX'); Keys = 'ctrl+snapshot'; Then = 'release' },
  # ShareX 21, the last release before 22 moved its interface to Avalonia; many people still run it.
  @{ Name = 'ShareX 21'; Exe = "$Tools\ShareX21\ShareX.exe"; Args = '-silent'; Procs = @('ShareX'); Keys = 'ctrl+snapshot'; Then = 'release' },
  @{ Name = 'Greenshot'; Exe = "$Tools\Greenshot\Greenshot.exe"; Procs = @('Greenshot'); Keys = 'snapshot'; Then = 'release' },
  @{ Name = 'Flameshot'; Exe = (Get-ChildItem "$Tools\flameshot" -Recurse -Filter flameshot.exe | Select-Object -First 1).FullName; Procs = @('flameshot'); Keys = 'snapshot'; Then = 'overlay' },
  @{ Name = 'Lightshot'; Exe = 'C:\Program Files (x86)\Skillbrains\lightshot\Lightshot.exe'; Procs = @('Lightshot'); Keys = $LightshotKeys; Then = 'overlay' },
  # Second batch (bench/run-2). Each uses its own default region shortcut, read from its config or
  # source: XerahS Ctrl+Shift+X, Snipaste and Snow Shot F1, PixPin Ctrl+1, ksnip Alt+Shift+R,
  # PicPick Shift+PrintScreen, Snagit PrintScreen. CloseTitles names a first-run window that is
  # not the main window (PixPin's welcome tour), closed like a new user would.
  @{ Name = 'XerahS'; Exe = "$Tools\XerahS\XerahS.exe"; Procs = @('XerahS'); Keys = 'ctrl+shift+x'; Then = 'release' },
  @{ Name = 'Snipaste'; Exe = "$Tools\Snipaste\Snipaste.exe"; Procs = @('Snipaste'); Keys = 'f1'; Then = 'overlay' },
  # PixPin and ksnip carry no version resource; Version is the release they were downloaded as.
  # PixPin's crashpad_handler.exe is left out: other programs ship a process with that name too.
  @{ Name = 'PixPin'; Exe = "$Tools\PixPin\PixPin\PixPin.exe"; Procs = @('PixPin'); Keys = 'ctrl+1'; Then = 'overlay'; Version = '3.6.6.0'; CloseTitles = 'Bienvenido|Welcome' },
  @{ Name = 'ksnip'; Exe = "$Tools\ksnip\ksnip.exe"; Procs = @('ksnip'); Keys = 'alt+shift+r'; Then = 'release'; Version = '1.10.1' },
  # Snow Shot starts an OCR helper process at launch; it counts as part of the tool.
  @{ Name = 'Snow Shot'; Exe = "$Tools\SnowShot\bin\snow_shot.exe"; Dir = "$Tools\SnowShot"; Procs = @('snow_shot', 'snow-ocr-process-1.5.3-windows-x64'); Keys = 'f1'; Then = 'overlay' },
  # PicPick asks to save the image when its editor closes: "Don't save" (Tab, then Enter).
  @{ Name = 'PicPick'; Exe = "$Tools\PicPick\picpick.exe"; Procs = @('picpick'); Keys = 'shift+snapshot'; Then = 'release'; OnClose = 'tab,return' },
  # Snagit as installed (the owner's licensed copy): its capture process, the editor it keeps
  # preloaded, and its helper. Its first capture shows a one-time "How to capture" tour; Warmup
  # presses the shortcut twice during the start-up wait so the timed presses see the real
  # capture screen, as a user's would after their first capture. Its default All-in-One capture
  # shows a toolbar under the region (image, video, panorama); its editor opens from the toolbar's
  # Capture Image button, which sits at (620, 690) for the harness's region.
  @{ Name = 'Snagit'; Exe = 'C:\Program Files (x86)\TechSmith\Snagit 13\Snagit32.exe'; Procs = @('Snagit32', 'SnagitEditor', 'SnagPriv'); Keys = 'snapshot'; Then = 'click@620/690'; Warmup = $true }
)

function Version($path) { if ($path) { (Get-Item $path).VersionInfo.ProductVersion } }
function PrivateMB($names) {
  if (-not $names) { return $null }
  $ids = @(Get-Process -Name $names -ErrorAction SilentlyContinue | ForEach-Object Id)
  if (-not $ids) { return 0 }
  $sum = (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $ids -contains $_.IDProcess } | Measure-Object WorkingSetPrivate -Sum).Sum
  [math]::Round($sum / 1MB, 1)
}
# XerahS quits when its main window is closed unless "Start minimized to tray" (SilentRun) is on,
# the setting that matches ShareX's -silent; its portable copy gets that, and nothing else.
# Flameshot 15, on a PC with more than one monitor, first shows a "pick a monitor" screen over the
# live desktop and opens its capture screen only after a click (ScreenGrabber::selectMonitorAndCrop).
# Its own "Capture Active Monitor" setting skips that step and opens the capture screen on the
# monitor under the pointer, which is what every other tool does on a press, so it is turned on.
# The zip is built with USE_PORTABLE_CONFIG: its settings live in flameshot.ini next to the exe.
function CaptureActiveMonitor($t) {
  if ($t.Name -ne 'Flameshot') { return }
  $ini = Join-Path (Split-Path $t.Exe) 'flameshot.ini'
  $lines = @(if (Test-Path $ini) { Get-Content $ini | Where-Object { $_ -notmatch '^captureActiveMonitor=' } })
  if ($lines -notcontains '[General]') { $lines = @('[General]') + $lines }
  $at = [array]::IndexOf($lines, '[General]')
  $lines = $lines[0..$at] + 'captureActiveMonitor=true' + $(if ($at + 1 -lt $lines.Count) { $lines[($at + 1)..($lines.Count - 1)] })
  $lines | Set-Content $ini -Encoding UTF8
}
function StartInTray($t) {
  if ($t.Name -ne 'XerahS') { return }
  $config = Join-Path (Split-Path $t.Exe) 'XerahS\Settings\ApplicationConfig.json'
  if (Test-Path $config) {
    (Get-Content $config -Raw) -replace '"SilentRun": false', '"SilentRun": true' | Set-Content $config -Encoding UTF8
  } else {
    New-Item -ItemType Directory -Force (Split-Path $config) | Out-Null
    '{ "SilentRun": true }' | Set-Content $config -Encoding UTF8
  }
}
# Sets a portable ShareX or Greenshot to open its editor after a capture and do nothing else.
# XerahS's region workflow gets AnnotateImage too; PicPick 7.7 opens its editor after a capture
# only from the "capture taken" popup it shows first, so that popup is turned off.
function OpenEditorAfterCapture($t) {
  $dir = Split-Path $t.Exe
  if ($t.Name -eq 'XerahS') {
    $config = Get-ChildItem (Join-Path $dir 'XerahS\Settings') -Filter 'WorkflowsConfig-*.json' | Select-Object -First 1
    $json = Get-Content $config.FullName -Raw | ConvertFrom-Json
    ($json.Hotkeys | Where-Object { $_.TaskSettings.Job -eq 'RectangleRegion' }).TaskSettings.AfterCaptureJob = 'AnnotateImage'
    $json | ConvertTo-Json -Depth 100 | Set-Content $config.FullName -Encoding UTF8
  } elseif ($t.Name -eq 'PicPick') {
    $ini = Join-Path $dir 'picpick.ini'
    $lines = @(Get-Content $ini | Where-Object { $_ -notmatch '^CaptureShowNotification=' })
    $i = [array]::IndexOf($lines, '[Setting]')
    $lines = $lines[0..$i] + 'CaptureShowNotification=0' + $lines[($i + 1)..($lines.Count - 1)]
    $lines | Set-Content $ini -Encoding UTF8
  } elseif ($t.Procs -contains 'ShareX') {
    $config = Join-Path $dir 'ShareX\ApplicationConfig.json'
    New-Item -ItemType Directory -Force (Split-Path $config) | Out-Null
    if (Test-Path $config) {
      (Get-Content $config -Raw) -replace '"AfterCaptureJob": "[^"]*"', '"AfterCaptureJob": "AnnotateImage"' | Set-Content $config
    } else {
      '{ "DefaultTaskSettings": { "AfterCaptureJob": "AnnotateImage" } }' | Set-Content $config
    }
  } elseif ($t.Procs -contains 'Greenshot') {
    # The first line keeps Greenshot storing its settings next to it (a portable copy's marker).
    @(';dummy config, used to make greenshot store the configuration in this directory',
      '[Core]', 'Language=en-US', 'IsFirstLaunch=False', 'Destinations=Editor',
      '[Editor]', 'SuppressSaveDialogAtClose=True') | Set-Content (Join-Path $dir 'greenshot.ini')
  }
}
# Count every file in the measured tool's folder.
function DiskBytes($t) {
  if (-not $t.Exe) { return $null }
  $dir = if ($t.Dir) { $t.Dir } elseif ($t.Name -eq 'Flameshot') { Split-Path (Split-Path $t.Exe) } else { Split-Path $t.Exe }
  [long](Get-ChildItem -LiteralPath $dir -Recurse -File | Measure-Object Length -Sum).Sum
}
function DiskMB($t) {
  $bytes = DiskBytes $t
  if ($null -ne $bytes) { [math]::Round($bytes / 1MB, 1) }
}
# Sends WM_CLOSE to the visible windows of these processes whose title matches the pattern.
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class BenchWin {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static void Close(int[] pids, string pattern) {
    EnumWindows((h, l) => { uint pid; GetWindowThreadProcessId(h, out pid); var t = new StringBuilder(256); GetWindowText(h, t, 256);
      if (IsWindowVisible(h) && Array.IndexOf(pids, (int)pid) >= 0 && System.Text.RegularExpressions.Regex.IsMatch(t.ToString(), pattern)) PostMessage(h, 0x10, IntPtr.Zero, IntPtr.Zero);
      return true; }, IntPtr.Zero);
  }
}
'@
function CloseWindows($names, $pattern) {
  $ids = [int[]]@(Get-Process -Name $names -ErrorAction SilentlyContinue | ForEach-Object Id)
  if ($ids) { [BenchWin]::Close($ids, $pattern) }
}
function Median($values) {
  $sorted = @($values | Sort-Object)
  if (!$sorted.Count) { return $null }
  $middle = $sorted.Count -shr 1
  if ($sorted.Count % 2) { return $sorted[$middle] }
  return ($sorted[$middle - 1] + $sorted[$middle]) / 2
}

function Confirm-CaptureSeries($presses, $tool, $count) {
  if ($presses.Count -ne $count) { throw "$($tool.Name) returned $($presses.Count) of $count presses" }
  $owner = [IO.Path]::GetFileName($tool.Exe) + '/'
  $allowed = @('escape')
  if ($tool.Name -in 'Snipaste', 'PixPin') { $allowed += 'confirmed' }
  if ($tool.Name -eq 'Flameshot') { $allowed += 'posted-escape' }
  for ($i = 0; $i -lt $count; $i++) {
    $press = $presses[$i]
    if ($press.run -ne $i -or $press.protocol -ne 'marker-v1' -or $press.frozen -le 0 -or
        $press.closed -notin $allowed -or $press.top -notlike "$owner*") {
      throw "$($tool.Name) invalid capture $i. $($press | ConvertTo-Json -Compress)"
    }
  }
}

$results = @()
if ($Only) { $suite = @($suite | Where-Object { $Only -contains $_.Name }) }
if ($Editor) { $suite = @($suite | Where-Object Then); if (-not $PSBoundParameters.ContainsKey('Idle')) { $Idle = 10 } }
foreach ($t in $suite) {
  if ($t.Exe -and -not (Test-Path $t.Exe)) { Write-Host "skip $($t.Name): not found"; continue }
  Write-Host "== $($t.Name)"
  StartInTray $t
  CaptureActiveMonitor $t
  if ($Editor) { OpenEditorAfterCapture $t }
  if ($t.Exe) {
    $info = New-Object System.Diagnostics.ProcessStartInfo $t.Exe
    if ($t.Args) { $info.Arguments = $t.Args }
    $info.UseShellExecute = $false
    if ($t.Env) { foreach ($k in $t.Env.Keys) { $info.EnvironmentVariables[$k] = $t.Env[$k] } }
    [System.Diagnostics.Process]::Start($info) | Out-Null
    # A first run can open a welcome window (ShareX does, even with -silent); close it like a new
    # user would, so the tool sits in the tray as it normally does.
    Start-Sleep -Seconds 20
    Get-Process -Name $t.Procs -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | ForEach-Object { $_.CloseMainWindow() | Out-Null }
    if ($t.CloseTitles) { CloseWindows $t.Procs $t.CloseTitles }
    if ($t.Warmup) { if ($Pattern) { & $Latency pattern $t.Keys 2 1500 | Out-Null } else { & $Latency $t.Keys 2 1500 | Out-Null } }
    Start-Sleep -Seconds $Idle
  }
  if ($Editor) {
    if ($t.Then -notin 'release','overlay' -and $t.Then -notmatch '^click@\d+/\d+$') {
      throw "Editor timing requires a left-button release for $($t.Name)"
    }
    $names = ($t.Procs | ForEach-Object { "$_.exe" }) -join ','
    $lines = @(& $Latency editor $t.Keys $Runs $names $t.Then @(if ($t.OnClose) { $t.OnClose }) | ForEach-Object { $_ | ConvertFrom-Json })
    $opens = @($lines | Where-Object { $null -ne $_.editor_mb })
    $diskBytes = DiskBytes $t
    $results += [pscustomobject]@{
      tool = $t.Name; version = $(if ($t.Version) { $t.Version } else { Version $t.Exe }); disk_bytes = $diskBytes
      disk_mb = $(if ($null -ne $diskBytes) { [math]::Round($diskBytes / 1MB, 1) })
      idle_mb = ($lines | Where-Object { $null -ne $_.idle_mb } | Select-Object -First 1).idle_mb
      editor_clock = $(if ($t.Then -ne 'overlay') { 'left-button-up' })
      first_ms = ($opens | Select-Object -First 1).ms
      median_ms = (Median ($opens | Select-Object -Skip 1 | Where-Object ms | ForEach-Object { [double]$_.ms }))
      editor_mb = (Median ($opens | ForEach-Object { [double]$_.editor_mb }))
      after_close_mb = (Median ($opens | ForEach-Object { [double]$_.after_mb }))
      misses = @($lines | Where-Object { $_.miss }).Count
      runs = $lines
    }
    Write-Host ($results[-1] | ConvertTo-Json -Compress -Depth 4)
    Get-Process -Name $t.Procs -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 3
    continue
  }
  $memory = @()
  if ($t.Procs) { for ($i = 0; $i -lt 12; $i++) { $memory += PrivateMB $t.Procs; Start-Sleep -Seconds 5 } }
  if ($Pattern) {
    try {
      $presses = @(& $Latency pattern $t.Keys $Runs 1500 | ForEach-Object { $_ | ConvertFrom-Json })
      if ($LASTEXITCODE) { throw "$($t.Name) capture observer failed" }
      Confirm-CaptureSeries $presses $t $Runs
    } finally {
      if ($t.Procs) { Get-Process -Name $t.Procs -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 3 }
    }
    $frozen = @($presses | Select-Object -Skip 1 | ForEach-Object { [double]$_.frozen })
    $results += [pscustomobject]@{
      tool = $t.Name; version = $(if ($t.Version) { $t.Version } else { Version $t.Exe }); keys = $t.Keys; disk_mb = (DiskMB $t)
      idle_private_mb = (Median $memory); memory_samples = $memory
      first_frozen_ms = $presses[0].frozen
      frozen_median_ms = (Median $frozen)
      frozen_min_ms = ($frozen | Measure-Object -Minimum).Minimum
      frozen_max_ms = ($frozen | Measure-Object -Maximum).Maximum
      runs_frozen_ms = @($presses | ForEach-Object { $_.frozen })
      runs = $presses
    }
    Write-Host ($results[-1] | ConvertTo-Json -Compress -Depth 4)
    continue
  }
  # The tool's process names: a whole-screen redraw counts as its capture screen only while one of
  # its windows is in front (see the latency tool).
  $presses = @(& $Latency $t.Keys $Runs 1500 (($t.Procs | ForEach-Object { "$_.exe" }) -join ',') | ForEach-Object { $_ | ConvertFrom-Json })
  $times = @($presses | Where-Object { $_.ms } | ForEach-Object { [double]$_.ms })
  $results += [pscustomobject]@{
    tool = $t.Name; version = $(if ($t.Version) { $t.Version } else { Version $t.Exe }); keys = $t.Keys; disk_mb = (DiskMB $t)
    idle_private_mb = (Median $memory); memory_samples = $memory
    first_ms = ($presses | Select-Object -First 1).ms
    median_ms = (Median ($times | Select-Object -Skip 1))
    misses = @($presses | Where-Object { $_.miss }).Count
    runs_ms = $times
    windows = @($presses | ForEach-Object window | Where-Object { $_ } | Sort-Object -Unique)
    closed = @($presses | ForEach-Object closed | Group-Object | ForEach-Object { "$($_.Name)=$($_.Count)" })
  }
  Write-Host ($results[-1] | ConvertTo-Json -Compress)
  # Snagit's SnagPriv helper can run elevated, out of this session's reach; it is left to exit.
  if ($t.Procs) { Get-Process -Name $t.Procs -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 3 }
}
$machine = [pscustomobject]@{
  os = (Get-CimInstance Win32_OperatingSystem).Caption + ' ' + [Environment]::OSVersion.Version
  cpu = (Get-CimInstance Win32_Processor).Name.Trim()
  gpu = (Get-CimInstance Win32_VideoController | Where-Object { $_.Name -notmatch 'Virtual|Parsec' } | Select-Object -First 1).Name
  date = (Get-Date -Format 'yyyy-MM-dd')
}
[pscustomobject]@{ machine = $machine; results = $results } | ConvertTo-Json -Depth 6 | Set-Content $Out
Write-Host "done: $Out"
