; SnapEye single-file installer (Inno Setup 6). It is only a carrier: it unpacks the program to a temporary
; folder and runs the app's own `SnapEye.exe --install`, which does the per-user install (no administrator
; prompt, Start menu, Settings > Apps entry, PATH, start with Windows). The install logic therefore lives in one
; place (crates/snapeye-app/src/install.rs) and Settings > Apps uninstalls through the app's own `--uninstall`.
; Build: scripts/package-windows-installer.ps1 (passes /DAppVersion=... /DX64Dir=... /DArm64Dir=...).
#ifndef AppVersion
  #error Pass /DAppVersion=X.Y.Z
#endif
#ifndef X64Dir
  #error Pass /DX64Dir=<folder with the x64 SnapEye.exe, snapeye-cli.exe and studio_vcam_mf.dll>
#endif
#ifndef Arm64Dir
  #error Pass /DArm64Dir=<folder with the ARM64 SnapEye.exe, snapeye-cli.exe and studio_vcam_mf.dll>
#endif
#ifndef OutDir
  #define OutDir "."
#endif

[Setup]
AppId={{B7E2A4C6-5D0B-4E86-9C57-5E4A1B6E7A31}
AppName=SnapEye
AppVersion={#AppVersion}
AppPublisher=Blaine Miller
AppPublisherURL=https://github.com/blaineam/SnapEye
DefaultDirName={tmp}\SnapEyeSetup
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible arm64
ArchitecturesInstallIn64BitMode=x64compatible arm64
Uninstallable=no
CreateUninstallRegKey=no
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes
SetupIconFile=..\..\crates\snapeye-app\icons\icon.ico
LicenseFile=..\..\LICENSE
OutputDir={#OutDir}
OutputBaseFilename=SnapEye-Setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "..\..\LICENSE"; DestDir: "{tmp}\snapeye"; Flags: ignoreversion deleteafterinstall
Source: "..\..\THIRD-PARTY-NOTICES.txt"; DestDir: "{tmp}\snapeye"; Flags: ignoreversion deleteafterinstall
Source: "{#X64Dir}\SnapEye.exe"; DestDir: "{tmp}\snapeye"; Check: not IsArm64; Flags: ignoreversion deleteafterinstall
Source: "{#X64Dir}\snapeye-cli.exe"; DestDir: "{tmp}\snapeye"; Check: not IsArm64; Flags: ignoreversion deleteafterinstall
Source: "{#X64Dir}\studio_vcam_mf.dll"; DestDir: "{tmp}\snapeye"; Check: not IsArm64; Flags: ignoreversion deleteafterinstall
Source: "{#Arm64Dir}\SnapEye.exe"; DestDir: "{tmp}\snapeye"; Check: IsArm64; Flags: ignoreversion deleteafterinstall
Source: "{#Arm64Dir}\snapeye-cli.exe"; DestDir: "{tmp}\snapeye"; Check: IsArm64; Flags: ignoreversion deleteafterinstall
Source: "{#Arm64Dir}\studio_vcam_mf.dll"; DestDir: "{tmp}\snapeye"; Check: IsArm64; Flags: ignoreversion deleteafterinstall

[Run]
Filename: "{tmp}\snapeye\SnapEye.exe"; Parameters: "--install --quiet"; Flags: waituntilterminated; Check: WizardSilent
Filename: "{tmp}\snapeye\SnapEye.exe"; Parameters: "--install"; Flags: waituntilterminated; Check: not WizardSilent
