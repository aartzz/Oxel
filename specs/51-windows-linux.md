# 51 Windows and Linux

**Status:** not started · **Track:** B · **Size:** two sessions · **Needs:** 50, and testers with these systems

## Goal

Releases for Windows and Linux. CI builds and tests Linux on each push and Windows once a week.

## Build

1. **List what is only for macOS:** `cfg(target_os = "macos")`, `security` in `crates/github/src/vault.rs`, alerts, the global shortcut, title bar, menu bar, editors, paths, `open`, `codesign`, everything in 46.
2. **Tokens:** Credential Manager on Windows, Secret Service on Linux (`keyring` crate). Without one on Linux: explain, and keep the token only until the app closes.
3. **Window:** our title bar with the system's buttons, snap layouts on Windows, client-side decorations on Wayland, a menu button instead of the menu bar.
4. **Keys:** Ctrl for Cmd, with the usual ones for words and lines. The sheet and the menus show the right names.
5. **Files:** `%APPDATA%`, XDG folders, long paths, names that Windows forbids, line ends, git from "Git for Windows", its credential manager.
6. **Alerts, links, start:** toast notifications and D-Bus with buttons, `oxel://` in the registry and a `.desktop` file, "Open with".
7. **Fonts and drawing:** default fonts, fractional scaling, several screens, weak graphics cards (llvmpipe, remote desktop).
8. **Packages:** `.msi` or MSIX and winget, `.deb`, `.rpm`, AppImage, Flatpak with portals, AUR. Each with updates by its own way.
9. **Tests:** the driver's pictures for all three in CI, `testkit` with paths from Windows. Linux in a virtual machine here would need 20 GB: not on this disk, use CI.

## Done when

CI makes all packages and starts each one with the demo until the inbox shows. A person used each for a day. What differs from the Mac is written in the help.
