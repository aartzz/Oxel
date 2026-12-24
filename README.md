<div align="center">

<img src="assets/icon.webp" width="144" alt="Oxel's icon: a branching commit graph inside a gear">

# Oxel

**A fast, native Mac app for GitHub, with a full git client built in.**

[![CI](https://github.com/froziiik/Oxel/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/froziiik/Oxel/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
![macOS 13 or later](https://img.shields.io/badge/macOS-13%2B-black?logo=apple)
![Written in Rust](https://img.shields.io/badge/Rust-GPUI-d9512c?logo=rust)

[Features](FEATURES.md) · [Build it](#build-it) · [Privacy](#privacy) · [Contributing](#contributing)

</div>

Oxel replaces the browser tab you keep open for GitHub. It looks and works like github.com, but pages come from a
cache on your Mac, so they open at once and stay readable offline. It's written in Rust with
[GPUI](https://www.gpui.rs) and has no webview.

- **Quick.** With ten tabs open on an M2 Pro: 0.2 seconds to launch, 23 ms to open a cached page, 110 MB of memory.
- **One inbox** for all your accounts, with rules, snoozing and Mac alerts.
- **From issue to merged pull request** without leaving the app, apart from your editor.

**[See all features](FEATURES.md):** what's available, what's coming and what isn't planned.

## Build it

There's nothing to download yet. To build Oxel you need macOS 13 or later, [stable Rust](https://rustup.rs), git, and
Apple's command line tools (`xcode-select --install`).

```bash
git clone https://github.com/froziiik/Oxel.git
cd Oxel
tools/run.sh --release
```

That builds the app, signs it for your Mac and starts it. You sign in through github.com with a code, so Oxel never sees
your password.

**To look around without an account,** start the fake GitHub server with its demo content:

```bash
cargo run -p testkit --bin demo -- 4810
```

Then start Oxel in a second terminal, with a cache of its own:

```bash
OXEL_HOME=/tmp/oxel-demo OXEL_GITHUB=http://127.0.0.1:4810 OXEL_FAKE_TOKENS=1:demo-1 tools/run.sh
```

`OXEL_READ_ONLY=1` blocks every change to GitHub, if you'd rather try your real account that way first.

## Privacy

Oxel has no server and no telemetry. It talks to GitHub directly, and loads the images that pages contain. Your sign-in
is kept in the macOS Keychain, and the cache stays on your Mac. Signing out deletes that account's cache.

## Contributing

Bug reports and ideas are welcome in the [issues](https://github.com/froziiik/Oxel/issues). Before you send a pull
request, run what CI runs:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

One rule shapes the code: pages never touch the network. They read from a local store, which a sync engine fills in the
background. [docs/](docs/README.md) explains the architecture, where everything is, and how to add things. If you work on the
interface, [docs/gpui-notes.md](docs/gpui-notes.md) will save you time.

## License

[GPL-3.0-or-later](LICENSE). GitHub's colors and icons come from [Primer](https://github.com/primer) (MIT), and the
other themes are credited in [tools/themes/CREDITS.md](tools/themes/CREDITS.md).

Oxel is an independent project. It isn't affiliated with or endorsed by GitHub.
