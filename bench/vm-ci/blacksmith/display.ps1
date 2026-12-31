param([string]$Output)
$ErrorActionPreference = 'Stop'
if (!$Output) { $Output = Join-Path $PSScriptRoot 'evidence' }
Write-Host "Display evidence: $Output"
New-Item -ItemType Directory -Force $Output | Out-Null
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class DisplayMode {
    public static string Device;
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
    public struct Mode {
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst=32)] public string device;
        public ushort specVersion, driverVersion, size, driverExtra;
        public uint fields;
        public int positionX, positionY;
        public uint orientation, fixedOutput;
        public short color, duplex, yResolution, ttOption, collate;
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst=32)] public string form;
        public ushort logPixels;
        public uint bits, width, height, flags, frequency;
        public uint icmMethod, icmIntent, mediaType, ditherType, reserved1, reserved2, panningWidth, panningHeight;
    }
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern bool EnumDisplaySettings(string device, int index, ref Mode mode);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern int ChangeDisplaySettingsEx(string device, ref Mode mode, IntPtr hwnd, uint flags, IntPtr extra);
    public static Mode Read(int index) {
        var mode = new Mode {size=220};
        if (!EnumDisplaySettings(Device,index,ref mode)) throw new Exception("EnumDisplaySettings failed");
        return mode;
    }
}
'@
$initialAudit=@(& "$PSScriptRoot/harness/bin/display-audit.exe" 2>&1)
$initialAudit | Tee-Object -FilePath "$Output/display-before.tsv"
$monitor=@($initialAudit | Where-Object { $_ -like "monitor`t*" })
if ($monitor.Count -ne 1) { throw 'Expected one active primary display' }
[DisplayMode]::Device=$monitor[0].Split("`t")[1]
$before = [DisplayMode]::Read(-1)
$before | ConvertTo-Json | Set-Content "$Output/display-before.json"
$modes = @(for ($i=0; ; $i++) {
    $mode = New-Object DisplayMode+Mode
    $mode.size = 220
    if (![DisplayMode]::EnumDisplaySettings([DisplayMode]::Device,$i,[ref]$mode)) { break }
    [pscustomobject]@{width=$mode.width;height=$mode.height;hz=$mode.frequency;bits=$mode.bits}
})
$modes | ConvertTo-Json | Set-Content "$Output/supported-modes.json"
Write-Host ($modes | ConvertTo-Json -Compress)
$desired = $before
$desired.width=1920; $desired.height=1080; $desired.frequency=64; $desired.bits=32
$desired.size=220
$desired.fields=0x5c0000
$test = [DisplayMode]::ChangeDisplaySettingsEx([DisplayMode]::Device,[ref]$desired,[IntPtr]::Zero,2,[IntPtr]::Zero)
$test | Set-Content "$Output/mode-test.txt"
$apply=$null
if ($test -ne 0) { throw "1920x1080 64 Hz mode test failed: $test" }
$apply = [DisplayMode]::ChangeDisplaySettingsEx([DisplayMode]::Device,[ref]$desired,[IntPtr]::Zero,0,[IntPtr]::Zero)
if ($apply -ne 0) { throw "1920x1080 64 Hz apply failed: $apply" }
Start-Sleep 3
$after = [DisplayMode]::Read(-1)
[ordered]@{before=$before;test=$test;apply=$apply;after=$after} | ConvertTo-Json -Depth 4 | Set-Content "$Output/display-switch.json"
if ($after.width -ne 1920 -or $after.height -ne 1080 -or $after.frequency -ne 64) { throw 'Display mode did not stick' }
& "$PSScriptRoot/harness/bin/display-audit.exe" | Tee-Object -FilePath "$Output/display-pin.tsv"
if ($LASTEXITCODE) { throw "Display audit exited $LASTEXITCODE" }
Get-CimInstance Win32_OperatingSystem | Select-Object Caption,Version,BuildNumber | ConvertTo-Json | Set-Content "$Output/os.json"
Get-CimInstance Win32_Processor | Select-Object Name,NumberOfCores,NumberOfLogicalProcessors | ConvertTo-Json | Set-Content "$Output/cpu.json"
Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion | ConvertTo-Json | Set-Content "$Output/gpu.json"
query user | Set-Content "$Output/sessions.txt"
$global:LASTEXITCODE=0
