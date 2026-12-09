# rift

```stele
kind: system
purpose: rift — a launchd-owned daemon serving one append-only event log and an audio stream over a unix socket
commands:
  check: mise run check
  cover: mise run cover
invariants:
  - claim: "the daemon arms SIGHUP, SIGINT and SIGTERM before anything else in its boot, so a stop during the boot waits for the drain and never kills"
    anchor: ※ stop-signals-first
  - claim: "one instance, by an exclusive flock on run/serve.lock opened append, never create, so a second instance cannot even truncate the lock file"
    anchor: ※ one-instance-by-lock
  - claim: "the socket lives in a run/ directory the daemon creates 0700 and checks is this user's and closed to group and other, else it refuses and removes the socket"
    anchor: ※ socket-in-0700
```

A launchd-owned daemon: one append-only event log served over a unix socket, and an audio stream
its devices feed onto one clock. The design, paths, environment, command line and how each verb
behaves are `docs/index.html`; the wire contract, the stream's included, is `docs/protocol.html`.
This file holds what an agent runs: the commands and the map.

## Commands

```sh
mise run check     # the gate: fmt, clippy -D warnings, the end-to-end suite at 100 % line coverage, stele; one floodgate trace when floodgate is installed
mise run cover     # the suite under llvm-cov alone, naming any line it misses; mic.rs, speaker.rs exempt
mise run dist      # this host's release archive, the next YYYY.M.N stamped, to dist/ (unsigned)
mise run install   # a dev build to ~/.local/bin/rift-next, beside the release; setup never wires it
mise run check-engines   # engines/: fmt, lints, each engine's protocol logic at 100 % of lines against a stub model
mise run prove-engines   # engines/: all three on a throwaway daemon, the fixture and a fake output; PROVE_FAST=1 under load
mise run prove-diarize   # endpoint and diarize over fixtures/voices.pcm, one voice enrolled by the daemon's read; macOS, $DIARIZE_MODEL
mise run prove-scribe    # the same with scribe for words, then with --terms over fixtures/term.pcm; macOS, $SCRIBE_MODEL
```

The reference engines (`engines/`, a Cargo workspace, a uv project and a Swift package of their own; licences and
downloads in `engines/README.md`) run as `engines/target/release/endpoint <ear track> [--bar 0.5]
[--ceiling-ms 3000] [--grace-ms 512] [--short-ms 1500] [--silero <file>] [--smart-turn <file>]`, `engines/target/release/read-aloud
<mouth track> [--voice alba] [--pocket <dir>]`, `uv run --project engines/transcribe transcribe
<ear track> [--model <dir>] [--terms <file>]` (`--terms`: lines `Term` or `Term: heard, heard`,
your own file, never committed), and on macOS `engines/scribe/.build/release/scribe <ear track>
--model <dir> [--terms <file>]` (a Swift package; `<dir>` holds `parakeet-ultra/` and
`parakeet-ctc-110m-coreml/`; build with `--disable-keychain`), and on macOS
`engines/diarize/.build/release/diarize <ear track> --model <dir> [--profiles <dir>]` (its own
Swift package; `<dir>` holds `ls-eend/` and `speaker-diarization/`; `diarize enrol|forget`
in `engines/README.md`). Each stands, connects with `"from":"through"` so a start or reconnect resumes, and stops on a signal
as a device does. Coverage exempts each engine's `main.rs`, `models.rs`, `pocket.rs`,
`moonshine.py`, scribe's `Parakeet.swift` and diarize's `Fluid.swift`, and each Swift engine's
`main.swift` (its `check.sh` gates `Sources/Engine` alone): model and command-line lines alone,
each model held instead by one test over a fixture (`engines/fixtures/phrase.pcm`, Pocket TTS
saying "Please turn on the kitchen lights.", no recording of a person; diarize's
`voices.pcm`: Pocket TTS, `cargo run --release -p read-aloud --example fixture -- <out>
[<voice>=]<text>…`) that runs where its weights are (Moonshine's directory in
`$TRANSCRIBE_MODEL`, scribe's `--model` in `$SCRIBE_MODEL`, diarize's in `$DIARIZE_MODEL`) and
says `skipped` otherwise, the Swift engines' off macOS. `voices.pcm` regenerates byte for byte (verified 2026-11-27) from
`engines/`: `cargo run --release -p read-aloud --example fixture -- fixtures/voices.pcm "I think
we should leave early tomorrow morning." "marius=That works for me, although the traffic might be
heavy near the bridge." "Then let us take the train instead of the car." "marius=Six is far too
early for me, I am afraid."`; diarize's overlap test mixes its two later phrases in the test
itself. Per voice `<v>` of alba, azelma, cosette, eponine, fantine, javert, jean and marius,
`-- <v>.pcm "<v>=The museum opens at nine, but the queue starts much earlier on weekends."
"<v>=Please remember to water the plants while I am away next week." "<v>=We could paint the
fence blue if the hardware store still has some left."` makes the files behind the score tables
in `engines/README.md`, alba's committed as `fixtures/alba.pcm` (the model test's 14.5 s
enrolment); for alba, javert and marius, `-- x-<v>.pcm "<v>=I never said that the report was
finished, only that the numbers looked right to me." "<v>=Could you send the files again before
the meeting starts this afternoon?" "<v>=The weather was cold all week, and nobody wanted to walk
to the station."` the rest (`x-alba.pcm` the own voice against that profile); none but alba's is
committed. diarize keeps its own copy of scribe's socket plumbing
(`Sources/Engine/Wire.swift`): each Swift engine is a package of its own, its pin and gate apart.
FluidAudio resamples each call's audio with a fresh converter, whose edges every 20 ms put the
fixture at 32.9 dB SNR against a whole-file resample; so diarize brings 16 kHz to LS-EEND's 8 kHz
itself (`Decimator`, its filter state kept across frames, enrolment through the same) and hands it
on unresampled, and its steps are the same however the stream is cut (`chunked` in the model
tests; measured 2026-11-27 · the decimator 36.1 dB from FluidAudio's whole-file resample, which
keeps the 3.6 to 4 kHz the decimator stops). Swift 6.2.4 miscompiled the scribe
suite's closure-taking stderr helper, handing one call's closure to another, so its tests swap
the writer by `listen()` instead (observed 2026-11-26). llvm-cov sums line coverage per function,
so a closure written inline over several lines then `?` (`f(&mut |x| { … })?;`) leaves its `})?;`
line missed in the summary though `--show-missing-lines` names none; bind the closure first
(observed 2026-11-27 · read-aloud's `joins`).

The gate runs in hk's pre-push (`hk install --mise` once per clone) and in CI. `Cargo.toml`'s
`[lints]` tables are kept by hand, held by no gate; each `allow` carries its reason. Coverage
exempts `src/mic.rs` and `src/speaker.rs` alone (`--ignore-filename-regex` in `mise.toml` and
`ci.yaml`, kept alike): their lines open a real microphone or output, which no test may, so they
hold those lines and nothing else.

Coverage in `main` is fragile around new loops: a standing device's `exit` mid-loop writes a
profile whose counter expressions for unrelated regions of `main` read -1, cancelling a region
run once in the merge (observed 2026-11-26 · the drain's engine loop, its one count cancelled);
a region of its own (a method, a precomputed guard) holds its count.

## Map

| path | what |
| --- | --- |
| `.github/workflows/release.yaml` | a GitHub Release per merge to main, `YYYY.M.N`, `aarch64-apple-darwin` and `x86_64-unknown-linux-gnu`, signed by packslip |
| `src/main.rs` | the binary: `serve` (its plays and engines included), the clients `status`, `quiet`, `ears`, `keep`, `feed`, `listen`, `read`, `play`, `hush`, the file-fed `device`, then `setup` and `engine add`/`remove`/`list` (the signing included), `upgrade`, `version` |
| `src/ear.rs` | macOS: `device ear <name> --mic`, its loop, the Bluetooth rule (`pick`), the 16 kHz converter, and `Fake`, the suite's microphones under `$RIFT_MIC` |
| `src/mic.rs` | macOS: the cpal lines and coreaudio-rs's transport and built-in lookups alone, exempt from coverage |
| `src/mouth.rs` | macOS: `device mouth <name> --speaker`, its loop, the given-rate interpolator, the track's cutter, and `Fake`, the suite's outputs under `$RIFT_SPEAKER` |
| `src/speaker.rs` | macOS: the cpal output lines alone, exempt from coverage |
| `src/tail.rs` | `engine run tail <ear>`, the reference echo engine |
| `build.rs` | the build identity: `$RIFT_VERSION` (the release workflow's), else the crate version; then the short commit, `-dirty` over uncommitted work, `unknown` outside git; on macOS the Info.plist linked in |
| `tests/rift.rs` | the end-to-end suite: the built binary over temp roots via `RIFT_ROOT`, stub `launchctl`, `curl`, `security`, `openssl`, `codesign` and `scutil` planted on `PATH` and a temp `HOME` (also `HOTSWAP_TEST_HOME`) hotswap's layout is laid out in, a copy of the build its release, for `setup` and `upgrade`; `$RIFT_MIC`'s fake inputs for `--mic` and `$RIFT_SPEAKER`'s fake outputs for `--speaker`; a `Daemon` guard kills every process it holds, so one whose lines must count toward coverage ends by itself instead (a daemon by `shutdown` or a drain waited out, a file-fed device with its daemon, a standing one by a stop signal): a killed process writes no profile; `Started` kills what the `launchctl` stub started (its pids under `loaded/` and in `holder`, each checked to be this build), whose `bootout` and `kickstart` wait for the process to exit as launchd's do, so a new daemon never meets the old one's lock; every command run to its end goes through `bounded`, killed and named past 60 s |
| `docs/index.html` | the design page: what rift is and what comes next |
| `docs/protocol.html` | the wire contract, protocol 1 |

## Contract

The pages hold it; cite a section, never restate it here.

| what | where |
| --- | --- |
| `rift serve`: the boot, the drain | `docs/index.html#daemon` |
| the clients' output and exit codes, `rift version` | `docs/index.html#cli` |
| `rift device ear --mic`, its loop | `docs/index.html#microphone` |
| the signing identity, its calls, what was observed of TCC and launchd | `docs/index.html#identity` |
| plays and `rift device mouth --speaker`, in the daemon and in the mouth | `docs/index.html#mouth` |
| engines in the daemon, `rift engine add\|remove\|list` | `docs/index.html#engines` |
| `rift setup`: the plists, the steps, `--remove`, rollbacks | `docs/index.html#setup` |
| `rift upgrade`: the manifest, the signer | `docs/index.html#upgrade` |
| the wire: ops, events, codes | `docs/protocol.html#requests`, `#events` |
| devices, plays and engines on the wire | `docs/protocol.html#devices`, `#plays`, `#engines` |

<!-- @stele -->

## Hazards (0 active)


## Map

| node  | kind      | purpose                                                                                                                      | unfold                                           |
| ----- | --------- | ---------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------ |
| docs  | container | the design (`index.html`, GitHub Pages) and the wire contract (`protocol.html`)                                              | `stele unfold docs` · or read `docs/AGENTS.md`   |
| src   | container | the binary — `main.rs` (serve, the clients, setup, upgrade), the microphone and mouth devices, and the reference tail engine | `stele unfold src` · or read `src/AGENTS.md`     |
| tests | container | the end-to-end suite — the built binary over temp roots, stub launchctl and friends, fake mics and speakers                  | `stele unfold tests` · or read `tests/AGENTS.md` |

## Indexes

All invariants: `.stele/index/invariants.md` · all hazards: `.stele/index/hazards.md`

## Engine

`stele` CLI available → `stele root | unfold <id> | invariants --touching <path> | hazards | nodes --kind <k>`. MCP: `stele serve`.
No engine → everything above is complete; nested AGENTS.md files carry the detail (nearest file wins).
<!-- @end -->
