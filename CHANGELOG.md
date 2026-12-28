# Changelog

## 0.1.0-rc.2

The second release candidate brings Oxel to **Windows and Linux**.

- **macOS 13 or later:** a universal disk image for Apple silicon and Intel. Oxel isn't notarized by Apple, so macOS blocks its first start. Open it once, then choose **Open Anyway** under System Settings → Privacy & Security.
- **Windows x64:** an installer for your user. It isn't signed, so SmartScreen may warn you about it.
- **Linux x86_64:** a Debian package and an AppImage, for recent distributions with Vulkan. Without a Secret Service keyring, Oxel keeps your sign-in in memory until you quit.

Oxel needs Git on all three. Windows and Linux are experimental: videos open in your own player, and on Linux global shortcuts need X11.

**On the Mac, Oxel can now update itself.** It checks that an update is signed with our key, installs it after a click and restarts. macOS shouldn't block later versions again, so this should be the last time you need **Open Anyway**.

If you have 0.1.0-rc.1 on a Mac, download this version once more by hand and replace the app. Your accounts and settings stay, but macOS may ask you to allow Oxel to use its Keychain items again. Search in the command palette is faster.

Compare your download with SHA256SUMS. If a change has an uncertain delivery status, check GitHub before retrying. Please report problems with your system, its version, the Oxel version and the steps to reproduce. Remove private repository details from examples.

## 0.1.0-rc.1

This first release candidate brings GitHub notifications, issues, pull requests, reviews, Actions, Projects and local Git work into a native desktop app. You can keep selected repositories available offline and review queued comments before sending them.

This release candidate is for macOS 13 or later, as a universal disk image for Apple silicon and Intel. **Windows and Linux are coming with the second release candidate, 0.1.0-rc.2.**

The app has no Apple notarization yet, so macOS blocks its first start. Open it once, then choose **Open Anyway** under System Settings → Privacy & Security. Updates are announced in the app and installed manually.

Verify your download against SHA256SUMS. If a change has an uncertain delivery status, check GitHub before retrying. Please report problems with your macOS version, Oxel version and steps to reproduce. Remove private repository details from examples.

## 0.1.0-dev.1

Oxel brings GitHub inboxes, issues, pull requests, Actions and a local Git client into one desktop app.

This development build uses ad hoc signing on macOS. It has no Apple notarization. Windows and Linux support is still in development.
