<#
  Saves a PNG of the MyClicker window, title bar included, at its real pixel
  size. Used for the screenshots in docs/screenshots.

    .\scripts\capture.ps1 -Out docs\screenshots\main-light.png
#>
param([Parameter(Mandatory)][string]$Out)
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
public static class Cap {
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr v);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowW(string cls, string title);
    public struct RECT { public int L, T, R, B; }
    public static string Grab(IntPtr h, string path) {
        SetProcessDpiAwarenessContext(new IntPtr(-4));
        RECT r; GetWindowRect(h, out r);
        int w = r.R - r.L, hh = r.B - r.T;
        using (var bmp = new Bitmap(w, hh, PixelFormat.Format32bppArgb)) {
            using (var g = Graphics.FromImage(bmp)) {
                IntPtr dc = g.GetHdc();
                PrintWindow(h, dc, 2);
                g.ReleaseHdc(dc);
            }
            bmp.Save(path, ImageFormat.Png);
        }
        return w + "x" + hh;
    }
    public static IntPtr Find() { return FindWindowW("MyClicker.Main", null); }
}
"@
$h = [Cap]::Find()
if ($h -eq [IntPtr]::Zero) { Write-Output "window not found"; exit 1 }
[Cap]::Grab($h, [IO.Path]::GetFullPath($Out))
