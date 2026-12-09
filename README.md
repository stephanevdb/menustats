# MenuStats

Compact system stats in the macOS menu bar, with a BatFi-style panel when you click it.

- **Menu bar:** CPU, memory, GPU, disk, network, CPU temperature and power, in Classic, Pills or Rings style.
- **Overview:** per-core CPU, GPU clock and power, Neural Engine, memory pressure and bandwidth, per-interface network details, Wi‑Fi details, speed test, disk, temperatures and fans.
- **Processes:** top apps by CPU, memory, energy, network and disk (grouped by app), listening ports, process search, frozen-app detection, Docker containers and a "force quit all apps" button.
- **Cleanup:** Trash, caches, logs, Downloads, developer caches, Docker, unused apps, a System Data breakdown and a space map.
- **Alerts:** the menu bar turns red when CPU, memory pressure or free disk space need attention.

Requires macOS 14 (Sonoma) or later. Runs on Apple silicon and Intel; some stats (GPU clock, Neural Engine, power) are Apple silicon only.

## Install

```bash
brew tap stephanevdb/menustats https://github.com/stephanevdb/menustats
brew trust stephanevdb/menustats
brew install --cask menustats
```

`brew trust` is needed once on recent Homebrew versions, which only load casks from taps you've approved.

MenuStats is self-signed rather than notarized by Apple; the Homebrew cask clears the download quarantine so it opens normally.

## Build from source

```bash
./build.sh --install
```

Needs Xcode 16 or later. `./release.sh <version>` builds a universal zip for a GitHub release and updates `Casks/menustats.rb`.

## Windows

A Windows version lives in [`windows/`](windows). It draws the same Classic, Pills or Rings label (with the network column) directly on the taskbar, next to the clock, and opens the same panel when you click it: Overview, Processes, Cleanup and Settings.

Windows equivalents replace the Mac-only parts: Recycle Bin, temp files and browser caches in Cleanup; Windows' own memory counters (apps, kernel, modified, cached, committed); per-app GPU use instead of energy. There's no Neural Engine card, and temperatures appear only when Windows exposes them.

Build it with Rust and the Visual Studio C++ build tools:

```powershell
cd windows
cargo build --release
.\target\release\menustats.exe
```

MenuStats installs itself to `%LOCALAPPDATA%\Programs\MenuStats` the first time it runs. Right-click the taskbar label or its tray icon to hide the label, turn start at sign-in on or off, or quit.

It updates itself from GitHub releases: it checks every 6 hours and, when a newer release has a Windows build, downloads it, checks its SHA-256 digest and restarts into it. Settings › Updates turns this off or switches to asking first.

To release, push a `v*` tag (the same tags as the Mac app). The [Windows release](.github/workflows/windows-release.yml) workflow builds `MenuStats-windows-x64.exe` and attaches it to that release, creating the release if it doesn't exist yet.

## License

MIT
