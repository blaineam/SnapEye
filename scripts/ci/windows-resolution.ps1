# Lists the display modes Windows offers and switches to the requested one
# (or the closest at least that large, else the largest available).
#   windows-resolution.ps1 -Width 1920 -Height 1080
param([int]$Width = 0, [int]$Height = 0)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class Modes {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct DEVMODE {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmDeviceName;
        public ushort dmSpecVersion, dmDriverVersion, dmSize, dmDriverExtra;
        public uint dmFields;
        public int dmPositionX, dmPositionY;
        public uint dmDisplayOrientation, dmDisplayFixedOutput;
        public short dmColor, dmDuplex, dmYResolution, dmTTOption, dmCollate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmFormName;
        public ushort dmLogPixels;
        public uint dmBitsPerPel, dmPelsWidth, dmPelsHeight, dmDisplayFlags, dmDisplayFrequency;
        public uint dmICMMethod, dmICMIntent, dmMediaType, dmDitherType, dmReserved1, dmReserved2, dmPanningWidth, dmPanningHeight;
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettings(string device, int mode, ref DEVMODE dm);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettings(ref DEVMODE dm, uint flags);

    const int CURRENT = -1;
    const uint FIELDS = 0x80000 | 0x100000; // DM_PELSWIDTH | DM_PELSHEIGHT

    static DEVMODE Fresh() { var d = new DEVMODE(); d.dmSize = (ushort)Marshal.SizeOf(typeof(DEVMODE)); return d; }

    public static string Current() {
        var d = Fresh(); EnumDisplaySettings(null, CURRENT, ref d);
        return d.dmPelsWidth + "x" + d.dmPelsHeight;
    }

    public static List<string> Available() {
        var seen = new SortedSet<string>(); var list = new List<string>();
        var d = Fresh();
        for (int i = 0; EnumDisplaySettings(null, i, ref d); i++) {
            if (d.dmBitsPerPel != 32) continue;
            var key = d.dmPelsWidth + "x" + d.dmPelsHeight;
            if (seen.Add(key)) list.Add(key);
        }
        return list;
    }

    public static string Set(int w, int h) {
        DEVMODE best = Fresh(); bool found = false; long bestArea = long.MaxValue; DEVMODE largest = Fresh(); long largestArea = 0;
        var d = Fresh();
        for (int i = 0; EnumDisplaySettings(null, i, ref d); i++) {
            if (d.dmBitsPerPel != 32) continue;
            long area = (long)d.dmPelsWidth * d.dmPelsHeight;
            if (area > largestArea) { largest = d; largestArea = area; }
            if (d.dmPelsWidth >= w && d.dmPelsHeight >= h && area < bestArea) { best = d; bestArea = area; found = true; }
        }
        var chosen = found ? best : largest;
        chosen.dmFields = FIELDS;
        int r = ChangeDisplaySettings(ref chosen, 0);
        return chosen.dmPelsWidth + "x" + chosen.dmPelsHeight + (r == 0 ? " applied" : " failed (code " + r + ")");
    }
}
'@

Write-Host "current:   $([Modes]::Current())"
Write-Host "available: $([Modes]::Available() -join ', ')"
if ($Width -gt 0) {
    Write-Host "switching: $([Modes]::Set($Width, $Height))"
    Start-Sleep -Seconds 3
    Write-Host "now:       $([Modes]::Current())"
}
