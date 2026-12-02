# Shared display helpers for the CI scripts. Dot-source it: . ./windows-display-lib.ps1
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

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct DISPLAY_DEVICE {
        public uint cb;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string DeviceString;
        public uint StateFlags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string DeviceID;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string DeviceKey;
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplayDevices(string device, uint index, ref DISPLAY_DEVICE dd, uint flags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettingsEx(string device, ref DEVMODE dm, IntPtr hwnd, uint flags, IntPtr lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettingsEx(string device, IntPtr dm, IntPtr hwnd, uint flags, IntPtr lParam);

    const int CURRENT = -1;
    const uint FIELDS = 0x80000 | 0x100000; // DM_PELSWIDTH | DM_PELSHEIGHT

    static DEVMODE Fresh() { var d = new DEVMODE(); d.dmSize = (ushort)Marshal.SizeOf(typeof(DEVMODE)); return d; }

    static List<DISPLAY_DEVICE> Attached() {
        var list = new List<DISPLAY_DEVICE>();
        var dd = new DISPLAY_DEVICE(); dd.cb = (uint)Marshal.SizeOf(typeof(DISPLAY_DEVICE));
        for (uint i = 0; EnumDisplayDevices(null, i, ref dd, 0); i++) {
            if ((dd.StateFlags & 1) != 0) list.Add(dd); // attached to the desktop
            dd = new DISPLAY_DEVICE(); dd.cb = (uint)Marshal.SizeOf(typeof(DISPLAY_DEVICE));
        }
        return list;
    }

    public static string Describe() {
        var s = "";
        foreach (var dd in Attached()) {
            var d = Fresh(); EnumDisplaySettings(dd.DeviceName, CURRENT, ref d);
            s += dd.DeviceName + " [" + dd.DeviceString + "] " + d.dmPelsWidth + "x" + d.dmPelsHeight + " at " + d.dmPositionX + "," + d.dmPositionY + ((dd.StateFlags & 4) != 0 ? " primary" : "") + "\n";
        }
        return s.TrimEnd();
    }

    public static int Count() { return Attached().Count; }

    // Moves the first non-primary display: "left" and "above" butt against the primary;
    // "left-offset" sits to the left but 120 px lower, so the two only partly overlap vertically.
    public static string Layout(string side) {
        var all = Attached();
        DISPLAY_DEVICE? primary = null, other = null;
        foreach (var dd in all) { if ((dd.StateFlags & 4) != 0) primary = dd; else if (other == null) other = dd; }
        if (primary == null || other == null) return "need a primary and a second display";
        var po = Fresh(); EnumDisplaySettings(primary.Value.DeviceName, CURRENT, ref po);
        var dm = Fresh(); EnumDisplaySettings(other.Value.DeviceName, CURRENT, ref dm);
        int x = po.dmPositionX, y = po.dmPositionY;
        if (side == "left") { x = po.dmPositionX - (int)dm.dmPelsWidth; y = po.dmPositionY; }
        else if (side == "above") { x = po.dmPositionX; y = po.dmPositionY - (int)dm.dmPelsHeight; }
        else if (side == "left-offset") { x = po.dmPositionX - (int)dm.dmPelsWidth; y = po.dmPositionY + 120; }
        else return "unknown layout " + side;
        dm.dmPositionX = x; dm.dmPositionY = y; dm.dmFields = 0x20; // DM_POSITION
        int r = ChangeDisplaySettingsEx(other.Value.DeviceName, ref dm, IntPtr.Zero, 0x10000001, IntPtr.Zero); // CDS_UPDATEREGISTRY | CDS_NORESET
        if (r != 0) return "set position failed (code " + r + ")";
        r = ChangeDisplaySettingsEx(null, IntPtr.Zero, IntPtr.Zero, 0, IntPtr.Zero); // apply
        return other.Value.DeviceName + " moved to " + x + "," + y + (r == 0 ? " applied" : " failed (code " + r + ")");
    }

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
