param([int]$Rounds=9,[string]$Names='baseline')
$ErrorActionPreference='Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'CI only' }
$root = (Resolve-Path variants).Path
$env:ENQUADRE_SETTINGS_DIR="$root\eq-profile"
New-Item $env:ENQUADRE_SETTINGS_DIR -ItemType Directory -Force | Out-Null
Add-Type -AssemblyName System.Drawing,System.Windows.Forms
$bmp=New-Object Drawing.Bitmap 1280,720
$g=[Drawing.Graphics]::FromImage($bmp)
$g.Clear([Drawing.Color]::CadetBlue)
$bmp.Save("$root\eq-example.png",[Drawing.Imaging.ImageFormat]::Png)
$g.Dispose();$bmp.Dispose()
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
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
IntPtr h=FindWindow(title==null ? "Zed::Window" : "Enquadre.Window",title);
int pid;
if(h!=IntPtr.Zero && GetWindowThreadProcessId(h,out pid)!=0 && pid==p.Id && IsWindowVisible(h)==visible)return h;
Thread.Sleep(1);
}
throw new Exception("timeout "+title+" "+visible);
}
static void CheckFlush(){Marshal.ThrowExceptionForHR(DwmFlush());}
static double Ms(Stopwatch w){return Math.Round(w.Elapsed.TotalMilliseconds,2);}
[DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr hwnd);
[DllImport("user32.dll")] static extern int ReleaseDC(IntPtr hwnd,IntPtr dc);
[DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc,int x,int y);
static void Deliver(IntPtr h,int message,int key,int position){
    IntPtr result;
    if(SendMessageTimeout(h,message,key,position,2,3000,out result)==IntPtr.Zero) throw new Exception("overlay timeout");
}
static void Content(Stopwatch w,string label){
    var dc=GetDC(IntPtr.Zero);
    try {
        uint color;
        do {
            color=GetPixel(dc,512,384);
            if(color==0xa09e5f) {
                Console.WriteLine("content,{0},{1}",label,Ms(w));
                return;
            }
            Thread.Sleep(1);
        }while(w.ElapsedMilliseconds<4000);
        throw new Exception("Image missing "+label+" pixel "+color.ToString("X"));
    }finally{ReleaseDC(IntPtr.Zero,dc);}
}
public static void Test(string exe,int round,int delay){
    Thread.CurrentThread.CurrentCulture=System.Globalization.CultureInfo.InvariantCulture;
    var info=new ProcessStartInfo(exe){UseShellExecute=false};
    if(delay<0) info.Arguments=System.IO.Path.Combine(System.IO.Path.GetDirectoryName(exe),"eq-example.png");
    var label=System.IO.Path.GetFileNameWithoutExtension(exe)+","+round+","+delay;
    timeBeginPeriod(1);
    try{
        CheckFlush();
        var start=Stopwatch.GetTimestamp();
        var watch=Stopwatch.StartNew();
        using(var p=Process.Start(info)){
            try{
                if(delay<0){
                    Wait(null,true,p);
                    Console.WriteLine("start,{0},{1},{2}",label,start,Stopwatch.Frequency); Thread.Sleep(210); Content(watch,label);
                    return;
                }
                var tray=Wait("Enquadre",false,p);
                Wait("Enquadre selection",false,p);
                Thread.Sleep(150);
                var screen=GetDC(IntPtr.Zero);
                try {
                    if(GetPixel(screen,250,340)!=0xa09e5f)throw new Exception("Test window obscured");
                }finally{ReleaseDC(IntPtr.Zero,screen);}
                PostMessage(tray,0x312,1,0);
                var h=Wait("Enquadre selection",true,p);
                Thread.Sleep(100 + (round * 7) % 17);
                Deliver(h,0x201,1,80|(100<<16));
                Deliver(h,0x200,1,420|(580<<16));
                Deliver(h,0x202,0,420|(580<<16));
                for(int i=0;i<3;i++) Deliver(h,256,9,1);

                Thread.Sleep(delay);
                watch.Restart(); start=Stopwatch.GetTimestamp();
                PostMessage(h,256,13,1);
                IntPtr editor; int pid;
                do {
                    editor=FindWindow("Zed::Window",null);
                    if(editor!=IntPtr.Zero && IsWindowVisible(editor)) break;
                    Thread.Sleep(1);
                }while(watch.ElapsedMilliseconds<5000);
                var visible=Ms(watch);
                Console.WriteLine("start,{0},{1},{2}",label,start,Stopwatch.Frequency); Thread.Sleep(210); Content(watch,label);
                Console.WriteLine("visible,{0},{1}",label,visible);
                if(round==0){
                    Thread.Sleep(200);
                    using(var sample=new System.Drawing.Bitmap(800,560))
                    using(var graphics=System.Drawing.Graphics.FromImage(sample)){
                        graphics.CopyFromScreen(112,90,0,0,sample.Size);
                        sample.Save(exe+".png",System.Drawing.Imaging.ImageFormat.Png);
                    }
                }
                if(GetWindowThreadProcessId(editor,out pid)==0)throw new Exception("No editor "+label);
                using(var child=Process.GetProcessById(pid)){
                    if(child.MainModule.FileName!=exe)throw new Exception("Unexpected editor");

                    if(!child.HasExited)child.Kill();child.WaitForExit();
                }
                Thread.Sleep(100);
            }finally{if(!p.HasExited)p.Kill();p.WaitForExit();}
        }
    }finally{timeEndPeriod(1);}
}
}
'@
$marker = New-Object Windows.Forms.Form
$marker.StartPosition='Manual'
$marker.FormBorderStyle='None'
$marker.Location=New-Object Drawing.Point 40,40
$marker.Size=New-Object Drawing.Size 420,600
$marker.BackColor=[Drawing.Color]::CadetBlue
$marker.TopMost=$true
$marker.Show()
$marker.Refresh()
$variants=$Names.Split(',')
for($i=0;$i -lt $Rounds;$i++){
    foreach($delay in -1,0,250,(260 + ($i * 7) % 17)){
        for($j=0;$j -lt $variants.Count;$j++){
            [Windows.Forms.Application]::DoEvents()
            $name=$variants[($i+$j)%$variants.Count]
            @('onboarded on','snap off','magnifier off','check-updates off','shortcut 2 122') | Set-Content "$env:ENQUADRE_SETTINGS_DIR\settings.txt" -Encoding ASCII
            [Probe]::Test("$root\$name.exe",$i,$delay)
        }
    }
}
$marker.Close()

