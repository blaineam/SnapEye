# Reports and switches "Use HDR" (advanced colour) on a display, as the Settings app does.
#   windows-hdr.ps1 -Role vdd -On      windows-hdr.ps1 -Role vdd      (report only)
param([ValidateSet('vdd', 'hv')][string]$Role = 'vdd', [switch]$On)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-display-lib.ps1')

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class Hdr {
    [StructLayout(LayoutKind.Sequential)] struct LUID { public uint Low; public int High; }
    [StructLayout(LayoutKind.Sequential)] struct Header { public int Type; public uint Size; public LUID Adapter; public uint Id; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct SourceName { public Header H; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Gdi; }
    [StructLayout(LayoutKind.Sequential)] struct ColorInfo { public Header H; public uint Value; public uint Encoding; public uint Bits; }
    [StructLayout(LayoutKind.Sequential)] struct ColorState { public Header H; public uint Enable; }
    [StructLayout(LayoutKind.Sequential)] struct WhiteLevel { public Header H; public uint Level; }

    [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint flags, out uint paths, out uint modes);
    [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint flags, ref uint paths, byte[] pathInfo, ref uint modes, byte[] modeInfo, IntPtr topology);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "DisplayConfigGetDeviceInfo")] static extern int GetName(ref SourceName i);
    [DllImport("user32.dll", EntryPoint = "DisplayConfigGetDeviceInfo")] static extern int GetColor(ref ColorInfo i);
    [DllImport("user32.dll", EntryPoint = "DisplayConfigGetDeviceInfo")] static extern int GetWhite(ref WhiteLevel i);
    [DllImport("user32.dll", EntryPoint = "DisplayConfigSetDeviceInfo")] static extern int SetColor(ref ColorState i);

    const int PathSize = 72, ModeSize = 64;

    public static string Run(string gdi, bool enable) {
        uint np, nm; GetDisplayConfigBufferSizes(2, out np, out nm);
        var paths = new byte[np * PathSize]; var modes = new byte[nm * ModeSize];
        if (QueryDisplayConfig(2, ref np, paths, ref nm, modes, IntPtr.Zero) != 0) return "QueryDisplayConfig failed";
        for (int i = 0; i < np; i++) {
            int o = i * PathSize;
            var src = new SourceName { H = new Header { Type = 1, Adapter = new LUID { Low = BitConverter.ToUInt32(paths, o), High = BitConverter.ToInt32(paths, o + 4) }, Id = BitConverter.ToUInt32(paths, o + 8) } };
            src.H.Size = (uint)Marshal.SizeOf(typeof(SourceName));
            if (GetName(ref src) != 0 || !string.Equals(src.Gdi, gdi, StringComparison.OrdinalIgnoreCase)) continue;
            // The target (the monitor itself) follows the 20-byte source block.
            var th = new Header { Adapter = new LUID { Low = BitConverter.ToUInt32(paths, o + 20), High = BitConverter.ToInt32(paths, o + 24) }, Id = BitConverter.ToUInt32(paths, o + 28) };
            string log = "";
            var info = new ColorInfo { H = th }; info.H.Type = 9; info.H.Size = (uint)Marshal.SizeOf(typeof(ColorInfo));
            int r = GetColor(ref info);
            log += "get colour info: " + (r == 0 ? "supported=" + ((info.Value & 1) != 0) + " enabled=" + ((info.Value & 2) != 0) + " bits=" + info.Bits : "error " + r) + "\n";
            if (enable) {
                var set = new ColorState { H = th, Enable = 1 }; set.H.Type = 10; set.H.Size = (uint)Marshal.SizeOf(typeof(ColorState));
                r = SetColor(ref set);
                log += "enable HDR: " + (r == 0 ? "ok" : "error " + r) + "\n";
                System.Threading.Thread.Sleep(3000);
                info = new ColorInfo { H = th }; info.H.Type = 9; info.H.Size = (uint)Marshal.SizeOf(typeof(ColorInfo));
                r = GetColor(ref info);
                log += "now: " + (r == 0 ? "supported=" + ((info.Value & 1) != 0) + " enabled=" + ((info.Value & 2) != 0) + " bits=" + info.Bits : "error " + r) + "\n";
            }
            var w = new WhiteLevel { H = th }; w.H.Type = 11; w.H.Size = (uint)Marshal.SizeOf(typeof(WhiteLevel));
            r = GetWhite(ref w);
            log += "SDR white level: " + (r == 0 ? (w.Level * 80 / 1000) + " nits" : "error " + r) + "\n";
            return log;
        }
        return "display " + gdi + " not found in the active paths";
    }
}
'@

$device = [Modes]::DeviceFor($Role)
Write-Host "display: $device ($Role)"
Write-Host ([Hdr]::Run($device, [bool]$On)).TrimEnd()
