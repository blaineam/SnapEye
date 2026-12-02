# Target platforms

## Windows
Windows 10 1903+ and Windows 11, x64 and ARM64. Distribution: Microsoft Store
(MSIX) and GitHub releases.

## Linux

| Distro | Session | Notes |
|---|---|---|
| SteamOS (Steam Deck) | KDE Plasma Wayland (desktop mode), gamescope in game mode | Read-only root: **Flatpak only**. Primary gaming target. Game-mode capture uses gamescope's PipeWire stream. AMD VAAPI encode. |
| Ubuntu (22.04+), Linux Mint, Pop!_OS | GNOME Wayland/X11 | deb + Flatpak. GlobalShortcuts portal in 24.04+; X11 grab otherwise. |
| Debian (12+) | GNOME/KDE | deb + Flatpak. |
| Raspberry Pi OS (Bookworm+) | labwc/Wayland on Pi 4/5, arm64 | arm64 builds. Pi 4 has V4L2 H.264 encode; Pi 5 has none, so software x264-class encode, with lower default fps. |
| Fedora (40+) | GNOME Wayland | rpm + Flatpak. H.264 encoders come from RPM Fusion or Flathub's codec extension, so Flatpak is the smooth path. |
| Rocky / AlmaLinux / RHEL 9+ | GNOME Wayland | rpm (EPEL) + Flatpak. Older GStreamer and PipeWire, so minimum versions are tested here first. |

Added beyond your list:
- **Arch, Manjaro, EndeavourOS**: AUR package; same stack as SteamOS.
- **Bazzite, Nobara, ChimeraOS**: gaming distros, Flatpak.
- **openSUSE Tumbleweed/Leap**: rpm + Flatpak.
- **NixOS**: Nix flake.

Architectures: x86_64 and aarch64 (Pi, Asahi, ARM laptops).

Minimum stack: PipeWire 0.3.6x, xdg-desktop-portal 1.14+ (ScreenCast v4),
GStreamer 1.20+.

## macOS
Deferred. Core types and the backend trait already keep OS code out of
`snapeye-core`.
