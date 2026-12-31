<p align="center">
  <a href="https://wemiller.com/tools/snapeye/"><img src="docs/readme/icon.png" width="128" height="128" alt="SnapEye's app icon"></a>
</p>

<h1 align="center">SnapEye</h1>

<p align="center"><b>Screenshots and recording, the way they should feel.</b></p>

<p align="center">
  <a href="https://wemiller.com/tools/snapeye/download/"><img src="docs/readme/download.png" height="44" alt="Download SnapEye"></a>&nbsp;
  <a href="https://wemiller.com/tools/snapeye/app/"><img src="docs/readme/open.png" height="44" alt="Open SnapEye in your browser"></a>&nbsp;
  <a href="https://wemiller.com/tools/snapeye/"><img src="docs/readme/website.png" height="44" alt="See more on the website"></a>
</p>

<p align="center">
  <img src="docs/readme/hero.webp" width="100%" alt="SnapEye Studio with two people in an interview side by side, and the markup window with part of a screenshot blurred and an arrow drawn on it">
</p>

People who move from a Mac to Windows or Linux miss an odd little thing: the screenshot shortcut. Their fingers still press it. SnapEye makes something happen again.

One shortcut takes the screen, a window, or the bit you drag a box around. One more records it, with sound. The rest of the time you'd hardly know SnapEye is there.

## What it sees

- **Just the part you want.** Drag a box, or pick a window or a whole screen. Then add arrows and text, and blur what's private.
- **Video with sound.** Record the computer, your microphone or both, with your face in the corner if you like.
- **Your phone, as the good camera.** It works as a wireless camera and microphone, and as a remote for your computer.
- **The last good moment.** On Windows, a replay buffer keeps the last few minutes, so you can save something great after it happened.
- **A whole studio.** Switch between cameras and scenes, add titles, mix the sound and run your show from a list. It stays out of the way until you open it.
- **Nobody else.** No ads, no tracking, and no account for the free app. Your pictures go only where you send them.

## Free, and the Studio plan

| Free | SnapEye Studio plan |
|---|---|
| Screenshots, markup and screen recording | Recording from Studio |
| Your phone as camera, microphone and remote | Going live to streaming sites |
| Trying everything in Studio | NDI output, and the virtual camera and microphone |

The plan is optional. You can pay monthly, yearly, or once for good, and the app shows the prices.

## Get it

SnapEye 1.0.1 is an early build, so a few edges are still rough.

- **Windows 10 and 11:** [the installer](https://github.com/blaineam/SnapEye/releases/download/v1.0.1/SnapEye-Setup-1.0.1.exe).
- **Linux and SteamOS:** [Flatpak](https://github.com/blaineam/SnapEye/releases/download/v1.0.1/SnapEye.flatpak), or `.deb`, `.rpm` and AppImage files on [the release page](https://github.com/blaineam/SnapEye/releases/tag/v1.0.1).
- **Android:** [the app file or the F-Droid repository](https://wemiller.com/android-repo/).
- **Mac:** [the disk image](https://github.com/blaineam/SnapEye/releases/download/v1.0.1/SnapEye-1.0.1.dmg), for Apple silicon and macOS 14 or later.
- **Anything else:** [your browser](https://wemiller.com/tools/snapeye/app/), with nothing to install.

The App Store versions for iPhone, iPad and Mac aren't out yet.

## Build it yourself

You need [Rust](https://rustup.rs/).

```sh
git clone https://github.com/blaineam/SnapEye.git
cd SnapEye
cargo run -p snapeye-cli -- doctor     # what your system can do
cargo run -p snapeye-app               # the app, on Windows and Linux
```

[The SnapEye guide](design/GUIDE.md) lists every feature and has the steps for the Apple and Android apps. [How it's built](design/ARCHITECTURE.md) goes all the way down.

## Lend a hand

Bugs, ideas and pull requests are all welcome. [Open an issue](https://github.com/blaineam/SnapEye/issues), or read [how to contribute](CONTRIBUTING.md) first. We keep things friendly here, and the [code of conduct](CODE_OF_CONDUCT.md) says how. For a security problem, please use **Report a vulnerability** on the Security tab.

## License

SnapEye's code is free software under the [GNU AGPL, version 3 or later](LICENSE). Read it, learn from it, change it and share it, as long as you pass the same freedoms on. The Studio plan pays for the official builds and their updates, and [the guide](design/GUIDE.md#the-studio-plan-and-the-open-source) says how the two fit together.

The name, icon and artwork stay with SnapEye, and [TRADEMARKS.md](TRADEMARKS.md) explains what that means for a fork.

<p align="center"><sub>Made by <a href="https://wemiller.com">Blaine Miller</a>, along with <a href="https://wemiller.com/apps/">a whole family of apps</a>.</sub></p>
