[GameSpice Sim](https://github.com/gamespice-platform/sim) is the Rust GDExtension behind the hot paths of the [GameSpice](https://github.com/gamespice-platform) addons and the games built on them: the code that runs per tick, frame, player, bot or shot.

Requires Godot 4.7+.

**GameSpice Sim is required.** Install the native library on every machine that runs a game: players, dedicated servers and the second server process of a hosted solo game. New hot code is written in Rust only, with no GDScript version to fall back to. Some older script paths are still in some addons and games; they are being removed, so do not rely on them.

This is a GameSpice addon (MIT, built with Claude Code).

## Contents

| Where | What |
| --- | --- |
| [Who depends on it](#who-depends-on-it) | Addons, games and packs that use it |
| [Install](#install) | gs-bootstrap, a release, or your own game |
| [Build from source](#build-from-source) | Toolchain and commands |
| [Platforms](#platforms) | What is released and what is built from main only |
| [Versions and releases](#versions-and-releases) | API level, tags, main builds |
| [What it covers](docs/coverage.md) | Every module, by area |
| [Adding to it and testing](docs/adding.md) | Rules for new native code, checks and suites |
| [Design](docs/design.md) | Layout, precision, the module table |
| [API levels](docs/api-levels.md) | What each level added |
| [Native CI](docs/native-ci.md) | Workflows, scripts and release assets |
| [Web](docs/web.md) | The browser build |

## Who depends on it

This list is every GameSpice and Zee repository whose scripts, scenes, settings or `.gitignore` name `GSSim` or `addons/gs_sim` on its main branch. How much each one needs it differs.

| Kind | Repositories |
| --- | --- |
| Addons | gs-2d, gs-animation, gs-anticheat, gs-audio, gs-bot, gs-bot-record, gs-combat, gs-core, gs-effects, gs-flashlight, gs-fx, gs-game, gs-loadout, gs-map, gs-match, gs-mobile, gs-net, gs-npc, gs-npc-ai, gs-npc-ai-director, gs-objective, gs-player, gs-player-char, gs-player-controller, gs-profiler, gs-props, gs-replay, gs-server, gs-spawn, gs-spectate, gs-stats, gs-timer, gs-trail, gs-ui, gs-vehicle, gs-voice, gs-vote, gs-weapon, gs-weather |
| Games | game-airdrift, game-arena, game-deathrun, game-fatal-contact, game-g2gfast, game-hide-n-seek, game-hungario, game-murder-mystery, game-playground, game-playlot, game-prop-hunt, game-zombie-zone, mg-buses-from-hell, mg-dangerous-delivery, mg-look-at-me, mg-smash-copter, mg-wipeout |
| Packs and others | arena-weapons, fc-weapons-ww2, natural-disasters, npc-bugged-up, zee-gs-weapons, zz-medieval-weapons, zz-modern-weapons |

## Install

### With gs-bootstrap

[gs-bootstrap](https://github.com/gamespice-platform/bootstrap) clones a game with its addons, links them and downloads the native library for your machine, checked against the release's `SHA256SUMS.natives`.

```bash
git clone https://github.com/gamespice-platform/bootstrap.git
cd bootstrap
./bootstrap.sh --only playlot     # one game and what it needs; use bootstrap.ps1 on Windows
```

A game names the release it wants in its `.gitignore`, above the addon line:

```
# bootstrap-natives: gs-sim v0.2.78
/addons/gs_sim
```

Games pin different releases. If your gs-sim checkout is on main, gs-bootstrap installs main's CI build instead. `GS_NATIVES=pinned` keeps the pinned release, and `GS_NATIVES=none` skips the download. A library you built yourself is kept.

### From a release, in your own game

1. Copy `addons/gs_sim/` (the scripts) from the [release](https://github.com/gamespice-platform/sim/releases)'s `sim-<version>.tar.gz` into your project.
2. Unpack `gs_sim-<version>-<platform>.zip` for each platform you run or export at the project root. It holds `addons/gs_sim/bin/<platform>/` and an `addons/gs_sim/gs_sim.gdextension` that lists only that platform. For several platforms, keep one `.gdextension` with all their `[libraries]` lines.
3. Import once (`godot --headless --import`) so the engine lists the extension.

`GSSim.has(&"motor")` tells you whether a module is loaded and `GSSim.loaded()` lists all of them. Scripts reach a native class through `ClassDB` by name, never as a typed class.

## Build from source

You need Rust 1.94 or newer and Bash. The first build compiles the whole workspace and takes a while.

```bash
git clone https://github.com/gamespice-platform/sim.git gs-sim
cd gs-sim
bash ci/install.sh                                  # release build for this machine
bash ci/install.sh --platform android-arm64         # needs the rust target and ANDROID_NDK_HOME
bash ci/web.sh                                      # web library; emsdk 3.1.74, a pinned nightly, GODOT4_BIN
```

`ci/install.sh` writes `addons/gs_sim/bin/<platform>/` and `addons/gs_sim/gs_sim.gdextension`, both gitignored. `--profile debug` makes a debug build. iOS builds need a Mac with Xcode.

## Platforms

| Platform | In release v0.2.78 | Built by CI on main |
| --- | --- | --- |
| Linux x86_64, arm64 | Yes | Yes |
| Windows x86_64 | Yes | Yes |
| macOS arm64, x86_64, universal | Yes | Yes |
| Web (`web-wasm32`, `web-wasm32-threads`) | Yes | Yes |
| Android arm64, x86_64 | No | Yes |
| iOS arm64 (devices only, no simulator) | No | Yes |

The rows come from [`ci/targets.tsv`](ci/targets.tsv). The Linux libraries are built on Ubuntu 22.04. A web export must use Godot's dlink template with the matching web library: a plain web export does not start with a `.gdextension` in it ([web](docs/web.md)).

## Versions and releases

| What | How |
| --- | --- |
| API level | `LEVEL` in [`gs_sim_api.gd`](addons/gs_sim/gs_sim_api.gd) rises by one for anything new a game could call; [api-levels.md](docs/api-levels.md) has a line for each. `OLDEST` rises when something is removed or changes meaning. |
| Release | A `v*` tag builds every platform in `ci/targets.tsv` and attaches `gs_sim-<version>-<platform>.zip`, `natives.json` and `SHA256SUMS.natives` to the GitHub release. |
| Main builds | When every CI job on main is green, all platforms are published to `refs/natives/main`. A red run publishes nothing, so this can be behind main. |

Release gs-sim before an addon or game release that calls something new in it.

## Support

[Zee's Games](https://zeesgames.com) run on these addons. Report problems in the [issue tracker](https://github.com/gamespice-platform/sim/issues).
