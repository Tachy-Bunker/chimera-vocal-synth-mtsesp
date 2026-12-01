# MTS-ESP in the plugin

*Plan and running log. Updated on every turn of the work, so a compacted conversation can resume
from here. Branch: `feat/mts-esp`.*

## Goal

The CLAP/VST3/AU plugin (`crates/chimera-plugin`) acts as an MTS-ESP **client**: it follows the
tuning a master (ODDSound MTS-ESP Mini, or any other) sets, including every function of the client
API in `MTS-ESP/Client/libMTSClient.h`, with **realtime** (continuous) retuning. With no master,
nothing changes: 12-TET, and the output stays bit-identical.

## Sources

- Client: `F:\Work\Exomusica\Tools\inspo and resources\MTS-ESP\Client\` (0BSD). Vendored into
  `crates/chimera-plugin/vendor/mts-esp/` (`libMTSClient.h`, `libMTSClient.cpp`, `LICENSE`, README).
- The JUCE module (`juce_mts_esp`) is a C++ wrapper for JUCE. Chimera is not JUCE, so it is a
  usage reference only: RAII register/deregister, MTS SysEx parsing, the `channel - 1` convention.
- The client loads `LIBMTS` at runtime (Program Files\Common Files\MTS-ESP on Windows,
  `/Library/Application Support/MTS-ESP/libMTS.dylib` or `/usr/local/lib/libMTS.so` elsewhere).
  There is no link-time dependency.

## Decisions

1. **The engine (`crates/chimera`) is not changed.** The retune is a pitch ratio multiplied into the
   engine's existing voice bend (`Core::update_bend` → `Engine::set_bend`). The voice already glides
   toward that bend (`human_voice.rs`, `f0 *= pow(f0_target * bend / f0, …)`), so a changing retune
   is smooth. It is the same path as MPE pitch bend.
2. **Ratio 1.0 is exact.** The bend is `key * wheel * note * retune`, and `x * 1.0 == x`. Checked:
   `a_ratio_of_one_gives_exactly_the_plain_sound` (chunked render, bit for bit).
3. **Ratio from `MTS_RetuningAsRatio`.** No `pow` on the audio thread.
4. **Channel.** The note's MIDI channel, except when MPE is on: the client's step 6 says -1 then.
   Page keys pass -1.
5. **Which key is retuned.** The key whose pitch sounds (`Core::pitch_key`): the held key in Sing and
   Play; the key that said the line in Speak; a Beatbox hum's pitch key (host key − 24).
6. **Modes (step 4).** `mts_continuous` on: query at every 64-sample step (realtime). Off: query when
   the sounding key or its press changes. A release keeps the last retune.
7. **Filter (step 5).** `ShouldFilterNote` runs per host note-on, before the core. A dropped note-on
   marks its key, so its note-off is dropped too. Page keys are not filtered (they are not MIDI).
8. **Enable (step 7).** Param `mts` ("MTS-ESP", default on) is the JUCE `setEnabled`. Off: no queries,
   no filter, ratio back to 1.0.
9. **Params.** `mts`, `mts_continuous` (new ids, default on). No UI change: they show in the host's
   parameter list.
10. **SysEx (step 8).** nih-plug's `MidiSysEx` (CLAP, and VST3's `kMidiSysEx`) goes to
    `MtsClient::parse_midi_data`. Fixed 512-byte buffer. Parsed even when disabled, so re-enabling
    keeps the local tuning.
11. **Not in scope now** (each a proposal with a cost): the connection status on the web UI (step 9),
    the scale name on the UI (step 10), the JUCE wrapper's fallback reference frequency (the
    engine's A4 is fixed at 440 Hz), host per-note tuning expression.

## API inventory (`libMTSClient.h`)

| C function | Rust (`src/mts.rs`) | Used by |
|---|---|---|
| `MTS_RegisterClient` / `MTS_DeregisterClient` | `MtsClient::register` / `Drop` | `Chimera::default` |
| `MTS_HasMaster` | `has_master` | tests (status) |
| `MTS_Client_ShouldUpdateLibrary` | `should_update_library` | tests (status) |
| `MTS_ShouldFilterNote` | `should_filter_note` | filter (`retune.rs`) |
| `MTS_NoteToFrequency` | `note_to_frequency` | tests |
| `MTS_RetuningInSemitones` | `retuning_in_semitones` | tests |
| `MTS_RetuningAsRatio` | `retuning_as_ratio` | pitch (bend ratio) |
| `MTS_FrequencyToNote` | `frequency_to_note` | tests |
| `MTS_FrequencyToNoteAndChannel` | `frequency_to_note_and_channel` | tests |
| `MTS_GetScaleName` | `scale_name` | tests (status) |
| `MTS_GetPeriodRatio` / `…Semitones` | `period_ratio` / `period_semitones` | tests (status) |
| `MTS_GetMapSize` / `…StartKey` / `…RefKey` | `map_size` / `map_start_key` / `ref_key` | tests (status) |
| `MTS_ParseMIDIDataU` / `MTS_ParseMIDIData` | `parse_midi_data` / `parse_midi_data_signed` | SysEx (`lib.rs`) |
| `MTS_HasReceivedMTSSysEx` | `has_received_sysex` | tests |

"Tests (status)" means the function is wrapped and tested, but the plugin doesn't show it yet.

## Steps

- [x] Branch `feat/mts-esp`. Environment (below).
- [x] Plan (this file).
- [x] Vendor the client, `LICENSE`, README (`vendor/mts-esp/`). `build.rs` compiles it with `cc`.
      THIRD-PARTY-LICENSES gets the 0BSD text (`tools/third-party-notices.ts`).
- [x] `src/mts.rs`: all 19 C functions, `Send`, `Drop`; `MtsSysEx`.
- [x] `core.rs`: `set_retune` (joins `update_bend`), `pitch_key`, `presses`, `retune`.
- [x] `src/retune.rs`: `Retuner<T: Tuning>` with `accept`, `update`, `sysex`, `reset`; unit tests.
- [x] `lib.rs`: params `mts`, `mts_continuous`; `render_retuned` (64-sample steps); SysEx; reset.
- [x] `tests/mts.rs` (client with no master; a Scale/Octave SysEx; SysEx bytes) and
      `tests/retune.rs` (identity at ratio 1.0; a ratio moves the sung pitch; continuous vs note-on
      asks; a filtered key is silent; release keeps the retune; disabled asks nothing).
- [x] `cargo test -p chimera-plugin`: all pass (4 + 56 + 1 + 5 + 6 tests; `core_alloc` passes).
- [x] `bun run build` passes (wasm, tsc, vite).
- [x] `windows/build.sh` (Git Bash) finished: `target/bundled/CHIMERA.clap` and `CHIMERA.vst3` built.
      Not installed (`--install` copies into Common Files, outside the project).
- [x] `cargo build -p chimera-plugin --release --example ui_harness` passes.
- [~] `bun tools/plugin-e2e.ts`: 125 checks pass; one fails, "no errors on the page" (a poll's
      AbortError when the window closes). The same failure happens on `main` (worktree check), and
      `main` also flips "playing again goes back to it" on one run. Timing-sensitive, pre-existing.
- [x] `cargo test --workspace` passes, goldens included: the engine is unchanged.
- [x] `docs/plugin.md` has an MTS-ESP paragraph pointing here.
- [ ] Live test against a real master. Needs libMTS installed under Program Files, which is outside
      the project folder: waiting for the user's go-ahead.
- [ ] Commits on `feat/mts-esp`, small, with the Co-Authored-By line. Not pushed.

## Environment

- Tools in `F:\devtools`: Bun (`F:\devtools\bun\bin`), Cargo's registry (`F:\devtools\cargo`), and a
  second Rust install in `F:\devtools\rustup`: 1.91.1 with `wasm32-unknown-unknown`, which the C:
  toolchain didn't have. The C: rustup install is untouched.
- Shell for these builds (Git Bash): `export PATH=/f/devtools/bun/bin:$PATH RUSTUP_HOME=F:/devtools/rustup
  CARGO_HOME=F:/devtools/cargo`.
- Visual Studio 2019 Community has the MSVC x64 tools. `cl.exe` is not on PATH; `cc` finds it.
- The project's `target/`, `node_modules/` and `out/` (logs) stay in the project.
- The MTS-ESP sources are read from `F:\Work\Exomusica\Tools\inspo and resources\` and copied in.

## Open items

- Which hosts deliver SysEx to a plugin: untested.
- Linux and macOS: not built here. CI builds them; check the client's `dlopen` path and the C++
  standard library link there.
- A real master: the retune path against a live master is verified by reading only until libMTS is
  installed (see Steps).

## Log

- 2026-12-01: plan written; Bun installed; branch created.
- 2026-12-01: client vendored; `mts.rs`, `retune.rs`, core and lib wiring; tests. `cargo test -p
  chimera-plugin` passes. Fixed in the tests: a 100-cent SysEx byte is out of range (7 bits), and
  `engine().voice().source.f0` isn't the sung pitch: use the telemetry (`block[3]`). `bun run build`
  needed the wasm target: installed into `F:\devtools\rustup`.
- 2026-12-01: `windows/build.sh` builds; `ui_harness` builds; `cargo test --workspace` passes
  (goldens unchanged); plugin e2e 125/126, the failing check also fails on `main`. Playwright's
  headless shell went to `F:\devtools\ms-playwright`.
