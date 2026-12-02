# Sets the display scale of every active display, as the Settings app does
# (no sign-out needed). Used by CI to test captures on scaled displays.
#   windows-dpi.ps1 -Percent 150
#   windows-dpi.ps1 -Percent 200 -Role vdd     (only that display: vdd or hv)
param([Parameter(Mandatory = $true)][int]$Percent, [ValidateSet('', 'vdd', 'hv')][string]$Role = '')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-display-lib.ps1')

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class DisplayScale {
    [StructLayout(LayoutKind.Sequential)]
    struct LUID { public uint Low; public int High; }

    [StructLayout(LayoutKind.Sequential)]
    struct Header { public int Type; public uint Size; public LUID Adapter; public uint Id; }

    [StructLayout(LayoutKind.Sequential)]
    struct GetScale { public Header H; public int Min; public int Cur; public int Max; }

    [StructLayout(LayoutKind.Sequential)]
    struct SetScale { public Header H; public int Rel; }

    [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint flags, out uint paths, out uint modes);
    [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint flags, ref uint paths, byte[] pathInfo, ref uint modes, byte[] modeInfo, IntPtr topology);
    [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(ref GetScale info);
    [DllImport("user32.dll")] static extern int DisplayConfigSetDeviceInfo(ref SetScale info);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct SourceName { public Header H; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Gdi; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "DisplayConfigGetDeviceInfo")] static extern int GetSourceName(ref SourceName info);

    static readonly int[] Steps = { 100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500 };
    const int PathSize = 72, ModeSize = 64; // DISPLAYCONFIG_PATH_INFO / MODE_INFO

    public static string Apply(int percent, string only) {
        int target = Array.IndexOf(Steps, percent);
        if (target < 0) throw new ArgumentException("scale must be one of 100,125,150,175,200,...");
        uint np, nm;
        if (GetDisplayConfigBufferSizes(2, out np, out nm) != 0) throw new Exception("GetDisplayConfigBufferSizes failed");
        var paths = new byte[np * PathSize];
        var modes = new byte[nm * ModeSize];
        if (QueryDisplayConfig(2, ref np, paths, ref nm, modes, IntPtr.Zero) != 0) throw new Exception("QueryDisplayConfig failed");
        var log = "";
        for (int i = 0; i < np; i++) {
            // The path starts with its source: adapter LUID (8 bytes), then id.
            var h = new Header {
                Size = 0,
                Adapter = new LUID { Low = BitConverter.ToUInt32(paths, i * PathSize), High = BitConverter.ToInt32(paths, i * PathSize + 4) },
                Id = BitConverter.ToUInt32(paths, i * PathSize + 8),
            };
            if (!string.IsNullOrEmpty(only)) {
                var sn = new SourceName { H = h };
                sn.H.Type = 1; // GET_SOURCE_NAME
                sn.H.Size = (uint)Marshal.SizeOf(typeof(SourceName));
                if (GetSourceName(ref sn) != 0 || !string.Equals(sn.Gdi, only, StringComparison.OrdinalIgnoreCase)) continue;
            }
            var get = new GetScale { H = h };
            get.H.Type = -3; // GET_DPI_SCALE
            get.H.Size = (uint)Marshal.SizeOf(typeof(GetScale));
            int r = DisplayConfigGetDeviceInfo(ref get);
            if (r != 0) { log += "source " + i + ": get failed " + r + "\n"; continue; }
            int recommended = -get.Min; // index of the recommended scale in Steps
            int rel = target - recommended;
            if (rel < get.Min || rel > get.Max) { log += "source " + i + ": " + percent + "% not offered (range " + Steps[recommended + get.Min] + "-" + Steps[recommended + get.Max] + "%)\n"; continue; }
            var set = new SetScale { H = h, Rel = rel };
            set.H.Type = -4; // SET_DPI_SCALE
            set.H.Size = (uint)Marshal.SizeOf(typeof(SetScale));
            r = DisplayConfigSetDeviceInfo(ref set);
            log += "source " + i + ": recommended " + Steps[recommended] + "%, set " + percent + "% -> " + (r == 0 ? "ok" : "error " + r) + "\n";
        }
        return log;
    }
}
'@

$only = ''
if ($Role) { $only = [Modes]::DeviceFor($Role); Write-Host "setting $Percent% on $only ($Role)" }
Write-Host (([DisplayScale]::Apply($Percent, $only)).TrimEnd())
Start-Sleep -Seconds 3   # let the shell and windows settle on the new scale
