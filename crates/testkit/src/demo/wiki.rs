//! Demo wiki content for `acme/rocket`, plus `has_wiki` on `acme/website` without a repository.

use serde_json::json;

use crate::FakeGitHub;

use super::DemoState;

const DIAGRAM: &[u8] = include_bytes!("artifact.png");

const HOME_V1: &str = "\
# Rocket Wiki

Welcome to the engineering wiki for **acme/rocket**.

Start with [[Getting started]].
";

const HOME_V2: &str = "\
# Rocket Wiki

Welcome to the engineering wiki for **acme/rocket**.

## Navigation

- [[Getting started]]
- [[How it is built|Architecture]]

## Overview

[[images/diagram.png]]
";

const HOME_V3: &str = "\
# Rocket Wiki

Welcome to the engineering wiki for **acme/rocket**.

## Quick Links

- [[Getting started]] for local setup
- [[How it is built|Architecture]] for subsystem design
- [Deploying guide](guides/Deploying.md) for rollouts

## Subsystems

| Subsystem | Owner | Language |
| --- | --- | --- |
| Flight loop | Mona Dev | Rust |
| Telemetry bus | Sam Work | Rust |
| Ground uplink | Priya Ops | Rust |

## Running the simulator

```bash
cargo run --bin rocket-sim -- --profile nominal
```

## System Diagram

[[images/diagram.png]]
";

const HOME_V4: &str = "\
# Rocket Wiki

Welcome to the engineering wiki for **acme/rocket**. This wiki tracks architecture notes,
runbooks, and release checklists for the propulsion controller.

## Quick Links

- [[Getting started]] for local setup and first build
- [[How it is built|Architecture]] for subsystem design and timing budgets
- [Deploying guide](guides/Deploying.md) for staging and flight rollouts
- See `Release-checklist.md` before tagging a release

## Subsystems

| Subsystem | Owner | Language | Cadence |
| --- | --- | --- | --- |
| Flight loop | Mona Dev | Rust | 500 Hz |
| Telemetry bus | Sam Work | Rust | 50 Hz |
| Ground uplink | Priya Ops | Rust | 10 Hz |
| Valve driver | Ada Lin | Rust | 1 kHz |

## Running the simulator

```bash
cargo run --bin rocket-sim -- --profile nominal --seed 42
```

## System Diagram

[[images/diagram.png]]
";

const GETTING_STARTED: &str = "\
# Getting Started

This guide walks through building and running `acme/rocket` locally.

## Prerequisites

- Rust 1.85 or newer
- `git` and `pkg-config`

## Building

```bash
cargo build --workspace
cargo test --workspace
```

## Next Steps

Read [[How it is built|Architecture]] or jump to [Deploying](guides/Deploying.md).
";

const ARCHITECTURE: &str = "\
# Architecture

`acme/rocket` is structured as a deterministic control loop paired with an asynchronous
telemetry pipeline.

## Design Goals

Every flight-critical decision must complete within a 2 ms budget without heap allocation
on the hot path. Diagnostic logging and uplink framing run on a separate lower-priority
worker so telemetry spikes never delay valve actuation.

## Control Loop

The control loop runs at 500 Hz. On each tick it samples pressure transducers, updates the
chamber state estimator, and computes injector throttle commands. State transitions are
explicit enum values so impossible combinations cannot be represented.

## Sensor Fusion

Raw ADC readings pass through a median filter followed by an exponential moving average.
Out-of-range samples increment a fault counter; three consecutive faults switch the channel
to its redundant pair and emit a warning frame.

## Telemetry Bus

Frames are encoded as length-prefixed binary records and written to a lock-free ring buffer.
A background task drains the ring buffer to disk and mirrors summaries over the ground link.
If the link stalls, the ring buffer drops the oldest diagnostic frames first while retaining
all fault and state-transition records.

## Safety Interlocks

Hardware watchdog timers sit downstream of the software controller. Software must strobe
the watchdog every tick; any missed window closes the main propellant valves automatically.

## Storage Layout

Flight logs are partitioned by mission timestamp into append-only segments. Each segment
ends with a checksum footer so partial writes after power loss can be truncated cleanly.

## Testing Strategy

Unit tests exercise state transitions with synthetic sensor traces, while hardware-in-the-loop
runs replay recorded static-fire captures against the real binary.
";

const RELEASE_CHECKLIST: &str = "\
# Release Checklist

Use this list before cutting a tagged release of `acme/rocket`.

- [x] Confirm all CI checks are green on `main`
- [x] Run 10-minute nominal burn in `rocket-sim`
- [x] Verify watchdog fault-injection test passes
- [ ] Update `CHANGELOG.md` with user-facing notes
- [ ] Tag release and publish flight artifacts
- [ ] Notify ground ops in the launch channel
";

const FAQ_RST: &str = "\
Frequently Asked Questions
==========================

Why is the control loop single-threaded?
----------------------------------------

A single pinned thread avoids lock contention and keeps worst-case latency predictable.

How do I replay a recorded burn?
--------------------------------

Pass the capture file to ``rocket-sim``::

    cargo run --bin rocket-sim -- --replay captures/static-fire-12.bin

Where are telemetry schemas documented?
---------------------------------------

Schemas live alongside the framing crate and are summarized in ``Architecture.md``.
";

const SIDEBAR_V1: &str = "\
### Rocket Wiki

- [[Home]]
- [[Getting started]]
";

const SIDEBAR_V2: &str = "\
### Rocket Wiki

- [[Home]]
- [[Getting started]]
- [[How it is built|Architecture]]
- [[Release-checklist]]
- [Deploying](guides/Deploying.md)
- [FAQ](FAQ.rst)
";

const FOOTER: &str = "\
_Acme Propulsion internal wiki — edit via Oxel or git._
";

const DEPLOYING: &str = "\
# Deploying

Follow these steps to roll out a new controller build to the test stand.

## Staging Bench

1. Flash the signed image to bench controller B.
2. Run the dry-valve sequence and inspect telemetry frames.
3. Confirm watchdog recovery after simulated bus reset.

## Flight Stand

Promote the same artifact hash from staging without rebuilding. Record the image digest
in the mission log before arming the stand.
";

pub fn install(gh: &FakeGitHub, state: &mut DemoState) {
    // Both repositories advertise wikis; only `acme/rocket` has a backing wiki repository.
    for repo in ["acme/rocket", "acme/website"] {
        if let Some(meta) = state.repos.get_mut(repo) {
            meta["has_wiki"] = json!(true);
        }
    }

    let wikis = gh.wikis();
    wikis.add(
        "acme/rocket",
        &[
            ("Home.md", HOME_V1.as_bytes()),
            ("Getting-started.md", GETTING_STARTED.as_bytes()),
            ("_Sidebar.md", SIDEBAR_V1.as_bytes()),
            ("_Footer.md", FOOTER.as_bytes()),
        ],
    );
    wikis.commit_at(
        "acme/rocket",
        "Ada Lin",
        "2026-02-04T14:22:00Z",
        "Add architecture notes and diagram",
        &[
            ("Architecture.md", Some(ARCHITECTURE.as_bytes())),
            ("images/diagram.png", Some(DIAGRAM)),
            ("Home.md", Some(HOME_V2.as_bytes())),
        ],
    );
    wikis.commit_at(
        "acme/rocket",
        "Priya Ops",
        "2026-03-19T11:45:00Z",
        "Add release checklist and deploy guide",
        &[
            ("Release-checklist.md", Some(RELEASE_CHECKLIST.as_bytes())),
            ("guides/Deploying.md", Some(DEPLOYING.as_bytes())),
        ],
    );
    wikis.commit_at(
        "acme/rocket",
        "Sam Work",
        "2026-04-08T16:10:00Z",
        "Add FAQ and expand home page",
        &[("FAQ.rst", Some(FAQ_RST.as_bytes())), ("Home.md", Some(HOME_V3.as_bytes()))],
    );
    wikis.commit_at(
        "acme/rocket",
        "Linus K",
        "2026-05-02T08:30:00Z",
        "Update subsystem table and sidebar links",
        &[("Home.md", Some(HOME_V4.as_bytes())), ("_Sidebar.md", Some(SIDEBAR_V2.as_bytes()))],
    );
}
