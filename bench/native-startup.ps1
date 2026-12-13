param([int]$Rounds=9,[string]$Names='base75,dialogs75,menus75',[int]$Captures=3,[switch]$Trace)
$ErrorActionPreference='Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'CI only' }
$root = (Resolve-Path variants).Path
if ($Trace) { $env:ENQUADRE_DEBUG_LOG="$root\timings.jsonl" }
$env:ENQUADRE_SETTINGS_DIR="$root\eq-profile"
New-Item $env:ENQUADRE_SETTINGS_DIR -ItemType Directory -Force | Out-Null
Add-Type -AssemblyName System.Drawing
$bmp=New-Object Drawing.Bitmap 1280,720
$g=[Drawing.Graphics]::FromImage($bmp)
$g.Clear([Drawing.Color]::CadetBlue)
$bmp.Save("$root\eq-example.png",[Drawing.Imaging.ImageFormat]::Png)
$g.Dispose();$bmp.Dispose()
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Diagnostics;
using System.Threading;
public class Probe {
[DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr FindWindow(string cls,string title);
[DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
[DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd,int message,int key,int pos);
[DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr hwnd,out int pid);
[DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr hwnd,int msg,int wp,int lp,int flags,int ms,out IntPtr reply);
[DllImport("dwmapi.dll")] static extern int DwmFlush();
[DllImport("winmm.dll")] static extern int timeBeginPeriod(int p);
[DllImport("winmm.dll")] static extern int timeEndPeriod(int p);
static IntPtr Wait(string title, bool visible,Process p){
var t=Stopwatch.StartNew();
while(t.ElapsedMilliseconds<6000){
IntPtr h=FindWindow("Enquadre.Window",title);
int pid;
if(h!=IntPtr.Zero && GetWindowThreadProcessId(h,out pid)!=0 && pid==p.Id && IsWindowVisible(h)==visible)return h;
Thread.Sleep(1);
}
throw new Exception("timeout "+title+" "+visible);
}
static void CheckFlush(){Marshal.ThrowExceptionForHR(DwmFlush());}
static double Ms(Stopwatch w){return Math.Round(w.Elapsed.TotalMilliseconds,2);}
public static void Test(string exe,int round,int captures){
Thread.CurrentThread.CurrentCulture=System.Globalization.CultureInfo.InvariantCulture;
timeBeginPeriod(1);
try{
var info=new ProcessStartInfo(exe){UseShellExecute=false,WindowStyle=ProcessWindowStyle.Hidden};
var watch=Stopwatch.StartNew();
using(var p=Process.Start(info)){
try{
var tray=Wait("Enquadre",false,p);
IntPtr unused;
if(SendMessageTimeout(tray,0,0,0,2,5000,out unused)==IntPtr.Zero)throw new Exception("not ready");
Wait("Enquadre selection",false,p);
double ready=Ms(watch);
Thread.Sleep(300);p.Refresh();
Console.WriteLine("tray,{0},{1},{2},{3},{4},{5},{6}",exe,round,ready,p.PrivateMemorySize64,p.WorkingSet64,p.TotalProcessorTime.TotalMilliseconds,p.Modules.Count);
for(int i=0;i<captures;i++){
CheckFlush();watch.Restart();
PostMessage(tray,0x312,1,0);
var h=Wait("Enquadre selection",true,p);
double shown=Ms(watch);
CheckFlush();
Console.WriteLine("capture,{0},{1},{2},{3},{4}",exe,round,i,shown,Ms(watch));
Thread.Sleep(90);
PostMessage(h,256,27,1);
Wait("Enquadre selection",false,p);
Thread.Sleep(120);
}
}finally{if(!p.HasExited)p.Kill();p.WaitForExit();}
}
if(captures>0){
info.Arguments=System.IO.Path.Combine(System.IO.Path.GetDirectoryName(exe),"eq-example.png");
watch.Restart();
using(var e=Process.Start(info)){
try{
while(watch.ElapsedMilliseconds<8000){e.Refresh();if(e.MainWindowHandle!=IntPtr.Zero && IsWindowVisible(e.MainWindowHandle))break;Thread.Sleep(2);}
if(e.MainWindowHandle==IntPtr.Zero)throw new Exception("no editor");
CheckFlush();double visible=Ms(watch);Thread.Sleep(350);e.Refresh();
Console.WriteLine("editor,{0},{1},{2},{3},{4}",exe,round,visible,e.PrivateMemorySize64,e.WorkingSet64);
}finally{if(!e.HasExited)e.Kill();e.WaitForExit();}
}
}
}finally{timeEndPeriod(1);}
}
}
'@
$variants=$Names.Split(',')
for($i=0;$i -lt $Rounds;$i++){
 for($j=0;$j -lt $variants.Count;$j++){
 $name=$variants[($i+$j)%$variants.Count]
 @('onboarded on','snap off','magnifier off','check-updates off','shortcut 2 122') | Set-Content "$env:ENQUADRE_SETTINGS_DIR\settings.txt" -Encoding ASCII
 [Probe]::Test("$root\$name.exe",$i,$Captures)
 }
}
