Optional native (Rust GDExtension) versions of hot simulation code from the GameSpice addons. Each module gives the same answers as the script it replaces. A game without the library, and every web export, simply runs the script.

Requires Godot 4.7+.

This is a GameSpice addon (MIT, built with Claude Code). `examples/sim_selftest.tscn` is the headless suite, and `cargo test` in `rust/` covers the kernels. The games in [Zee's Games](https://zeesgames.com) run on GameSpice addons and live servers, and they load this library where a build ships it. Bug reports go to the [issue tracker](https://github.com/gamespice-platform/sim/issues).

| Module | Replaces |
| --- | --- |
| bots | The sight scan of GameSpice Bot's brain |

## What it does

| Feature | State |
| --- | --- |
| Native (Rust) module that replaces the sight scan of GameSpice Bot's brain | Works |
| `GSSim.has(&"bots")` to detect a loaded module; Bot uses it by itself | Works |
| Opt-in web build (`ci/web.sh`, see `docs/web.md`) | Works, opt-in |
| Other modules | None yet: only `bots` is listed |

## Install / Getting started

1. Run `ci/install.sh` (needs a stable Rust toolchain). It builds this machine's library into `addons/gs_sim/bin/<platform>/` and writes `addons/gs_sim/gs_sim.gdextension`. Or unpack a release's `gs_sim-<version>-<platform>.zip` at the project root.
2. Open or import the project once so the engine lists the extension.

```bash
git clone https://github.com/gamespice-platform/sim && cd sim
ci/install.sh   # builds this machine's library into addons/gs_sim/bin/ (needs stable Rust)
```

## Use

Nothing to call. `GSSim.has(&"bots")` tells whether a module is loaded, and GameSpice Bot uses it on its own when present.

Keep `addons/gs_sim/bin/` and `gs_sim.gdextension` out of plain-template web exports. The opt-in web build is `ci/web.sh`; see [docs/web.md](docs/web.md).

## Testing

Link the sibling addons (`addons/gs_core`, `addons/gs_bot`), install a library, then run `examples/sim_selftest.tscn` headless with Godot. Its weapon suite (`examples/sim_weapon_selftest.tscn`) needs gs-weapon's addon (`addons/gs_weapon`, skipped when absent). Without a library the suite checks the fallback and says the native half was skipped. `cargo test` in `rust/` tests the kernels alone.

Design and numbers: [docs/design.md](docs/design.md). Writing a native twin and its parity suite for any addon: [GameSpice Core native-twins](../gs-core/docs/native-twins.md).

## Documentation

- [`docs/native-ci.md`](docs/native-ci.md): Native build, CI and release.
- [`docs/api-levels.md`](docs/api-levels.md): What each LEVEL in gs_sim_api.gd added.
- [`docs/design.md`](docs/design.md): Native (Rust, GDExtension) twins of hot script code in the Gamespice family, one module per job.
- [`docs/web.md`](docs/web.md): Status: works, being shipped (decided 2026-11-13).

## Used by

### Zee's Games

Zee's Games is a collection of games I made on GameSpice, for demonstration and for fun. They show what the platform can do, and they run on live servers you can join. Anybody can create games on GameSpice, and each addon is its own repository and can be used separately from the games and from the rest of GameSpice.

These games vendor this addon:

- [Fatal Contact](https://zeesgames.com/fatal-contact)
- [Airdrift](https://zeesgames.com/airdrift)
- [Playlot](https://zeesgames.com/playlot)
- [Hungario](https://zeesgames.com/hungario)
- [Buses From Hell](https://zeesgames.com/buses-from-hell)
- [Smash Copter](https://zeesgames.com/smash-copter)
- [Zombie Zone](https://zeesgames.com/zombie-zone)
- [Hide n Seek](https://zeesgames.com/hide-n-seek)
- [Prop Hunt](https://zeesgames.com/prop-hunt)
- [Murder Mystery](https://zeesgames.com/murder-mystery)
- [Deathrun](https://zeesgames.com/deathrun)
- [Wipeout](https://zeesgames.com/wipeout)
- [Dangerous Delivery](https://zeesgames.com/dangerous-delivery)
- [Look At Me](https://zeesgames.com/look-at-me)

The whole collection is at [zeesgames.com](https://zeesgames.com).

## Status

GameSpice is still a big work in progress and in active development. A lot of it works, but it is not ready yet.

GameSpice and the games built on it are now over 1.5 million lines of code as a whole. There is a lot to it, and that is a big part of why things take time. It is developed by one person right now, [gamemann](https://github.com/gamemann).

Expect rough edges and breaking changes. No dates are promised. Report problems on the [issue tracker](https://github.com/gamespice-platform/sim/issues).

## Licence

MIT licence, see [LICENSE](LICENSE). The only closed part of the [**GameSpice**](https://gamespice.net) platform is the web back end; you can use your own instead of GameSpice's.
