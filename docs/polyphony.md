# Polyphony and per-channel lyric position (plugin)

*Plan and running log, updated each turn. Branch: `feat/mts-esp` (or its successor).*

## Goal

1. **Voices**: a host parameter `Voices` (1–8, default 1) chooses how many notes can sound at once.
   Simultaneous note-ons sing the **same syllable**; the lyrics advance once per group.
2. **Canons**: each MIDI channel has its own lyric position, so channels sing at their own pace.
3. **Per-channel automation**: 16 host parameters `Lyric position ch 1..16`. Moving one sets that
   channel's position to a syllable: index = `floor(value × N)`, clamped to `N − 1`, where `N` is the
   syllable count. A move during a sounding note doesn't change that note; the next note starts there.
4. **Header label**: "MTS-ESP port by Tachy Bunker", dim, to the right of the CHIMERA header (top left).

## Decisions

- **Scope:** plugin only. The web page stays monophonic (its own `chimera-wasm` singer).
- **Voices = 1 is today's behaviour**: every event goes to core 0, the singer's own cursor is the lyric
  position, and the 16 position parameters all drive that one cursor (last moved wins).
- **Poly = `Voices > 1` and mode Sing.** Other modes (Play, Speak, Beatbox) use core 0 only.
- **Voice = one `Core`** (engine, singer, expression). `Choir` owns `MAX_VOICES = 8` cores, allocated in
  `initialize`; the first `Voices` of them render. Cores beyond the count are silent and stopped.
- **Shared state per voice.** `Shared`'s single `Pending` becomes one slot per voice, each with its
  own dirty flag. Main-thread senders copy what each voice needs (the body voice, the lyrics), so
  each core takes its own slot exactly as the single core does today. Only slot 0 reports telemetry.
- **Page keys** (the on-screen keys) go to core 0 and are monophonic, as today.
- **Chords:** note-ons on one channel within `CHORD_WINDOW = 30 ms` of the group's first note share its
  syllable. The channel's position advances once per group.
- **Voice allocation:** a free voice first; else steal the one that has been held longest (it gets a
  note-off). A note-off goes to the voice holding that channel and key.
- **Broadcast:** bend, pressure, slide, key pressure and all-off go to every active voice.
- **Retune** (MTS-ESP) stays per voice: the same client, one retune state per voice.
- **Level:** voices are summed, with no normalisation. Use `Gain` to set the level.
- **MPE with poly:** MPE gives each note its own channel, so each note would get its own position.
  Use MPE with `Voices = 1`. Documented in the parameter's help.
- **Transport restart:** when playback starts with "Restart Lyrics On Play", every channel's
  position returns to its parameter.

## Steps

- [x] `Shared`: one pending slot and dirty flag per voice. `edit` reaches every voice,
      `edit_primary` the first (page keys, pads, speech, hits, Speak). `send_voice` builds each
      voice's body with `Engine::prepare_voice` on the caller's thread; `send_lyrics` clones the
      syllables per slot.
- [x] `Core`: `set_slot`, intake reads its slot, `end_block` reports from slot 0 only, `set_position`,
      `lyric_count`, `mode`. `Singer::len` (engine, no sound change).
- [x] `src/choir.rs`: `Choir` (voices in use, poly switch, chords, per-channel positions, note
      routing, retuned summed render, restart, reset). `into_primary` for the single-core tests.
- [x] `Retuner`: one client, a retune state per voice (`update(core, voice, s)`).
- [x] `lib.rs`: `Voices` param (1–8), 16 `Ch n Lyric Position` params, the choir in `process`.
- [x] `tests/choir.rs` (7 tests): Voices = 1 is bit-identical to a plain core; a chord shares a
      syllable and the next chord advances; channels sing at their own pace; a position moved during
      a note waits for the next; one voice's position is the instrument's; oldest-stolen; other modes
      use the first voice.
- [x] `core_alloc` still passes. The first try failed: a `HumanVoice` clone keeps only the lengths of
      the engine's reserved buffers, so the score grew on the audio thread (46, then 18 allocations).
      Fix: each voice is prepared on the caller's thread instead of cloned.
- [x] UI: "MTS-ESP port by Tachy Bunker", `--label-quiet` (a colour, not opacity), 11 px, beside the
      wordmark (`src/ui/App.tsx`, `styles.css`). `bun tools/layout-lint.ts --mode play` passes; the
      duet page of the lint needs gitignored show files and times out on this clone.
- [x] The credit is a link to https://exomusica.com/resource/2. In the plugin's webview a link that
      opens a window goes to the system browser (`editor/mod.rs`, `open_link`), and only that address
      is allowed; the webview itself would otherwise show nothing, or a window of its own.
- [x] `cargo test --workspace`: 451 passed, 0 failed (goldens unchanged).
- [x] `ui_harness` builds; `plugin-e2e` passes all 126 checks; `windows/build.sh` rebuilt from scratch
      (the bundle in `target/bundled` is from 2026-12-02 01:55; the earlier one was stale).
- [x] Docs: `docs/plugin.md` paragraph for Voices and the positions.
- [ ] Commits, small, with the Co-Authored-By line (in progress).

## Log

- (start) plan written. Survey: the singer is monophonic (one key stack and cursor); `Pending` is a
  single slot consumed by one core; `HumanVoice` is `Clone`, and `LiveSyllable` is `Copy`.
- 2026-12-02: choir, positions, per-voice shared slots, tests and UI label in. The plugin's test suite
  passes (5 + 7 + 56 + 1 + 5 + 6); the MTS tests skip when a master runs, since they assume none.
  The poly path isn't checked in a host yet.
- 2026-12-02 (later): channel positions published to the editor (`Shared::channel_positions`, poll
  header grows by 16). The editor shows a coloured dot per channel above its syllable (a reserved row,
  so wrapped lines don't overlap), a legend, and a Voices knob beside the body pad (plugin only). The
  "next" playhead is hidden with more than one voice: it was voice 0's alone.
- Idle voices sleep: a voice silent for 0.5 s with no note held isn't rendered until a note starts on it.
- Cost (release, this machine, one core = 100%): 1 voice sounding 39%; 4 sounding 146%; 8 sounding 266%;
  8 in use with 1 sounding 53%. The engine's bench: one voice at 2x oversampling 45%, at 1x 19%.
- Layout lint (play, 1366x768): 5 readout shifts on encoder pages. The committed UI shows the same 5,
  so they predate these changes in this environment.
- Tests: plugin 82 passed, 0 failed.

