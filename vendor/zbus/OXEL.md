# Oxel's zbus 5 backport

This is the crates.io zbus 5.19.0 source under the included MIT license, without the upstream lockfile and original unnormalized manifest. Linux GPUI, AccessKit and ashpd still require 5.x. Cargo audit skips path dependencies, so check 5.x upstream advisories manually until this copy is retired.

For RUSTSEC-2026-0724, field_code.rs and fields.rs consume unknown header fields while retaining rejection of reserved code zero. header.rs discards unknown flag bits and preserves known ones. The regression test checks that a following reply serial still decodes.

Run `cargo test --manifest-path vendor/zbus/Cargo.toml --test header_extensions`. Remove the patch and this directory when the Linux dependency tree resolves to fixed upstream releases.
