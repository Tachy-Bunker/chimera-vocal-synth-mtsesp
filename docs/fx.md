# CHIMERA FX: the vocal tract as a filter

*Design and measurements. Crate: `crates/chimera-fx` (CLAP). Tract and resonator: `crates/chimera/src/fx.rs`.*

## What it is

A monophonic effect: the host's audio goes through the vocal tract's resonances (the same airway
model the voice uses, with no oscillator and no glottal source), and a note sets one more resonance
at its pitch. Notes are retuned by MTS-ESP, through the shared `mts-esp` crate.

- **Tract:** up to six resonances from the airway's linear model (`transfer_function` + `find_peaks`
  at a posture, 96 kHz), one per body (male, female, child). Each is a two-pole resonator, scaled
  by its level relative to the strongest.
- **Note:** a resonator at the note's frequency, bandwidth = frequency ÷ Resonance Q. It adds to the
  tract's output (`t + level · r`), so the note's centre gets a boost. The level fades in and out
  with the note; the centre glides between notes (Glide) and follows the MTS-ESP master while the
  note sounds.
- **Monophonic:** the last note held sounds; a note let go returns to the one underneath it.
- **Parameters:** Body, Resonance Q, Glide, Gain.
- **Test source:** the measurement harness (`examples/measure.rs`) feeds a saw. It is not a plugin
  control.

## Measurements (release, this machine, 48 kHz)

- Tract formants, male: 524, 1549, 2310, 3607, 4028 Hz (levels −3.5 … −6.8 dB, then −18 dB).
  Female and child are in the same ranges.
- Filter cost: 0.02–0.03% of one core in real time. The voice is 39% of a core for one sounding
  note, so the FX is about 1000× cheaper per note.
- A note at 440 Hz lifts the saw's 440 Hz harmonic by +3.4 dB; at 880 Hz, +3.6 dB. (A pure tone at
  the centre would get +6 dB; a saw's neighbouring harmonics take part of it.)

## Traps found on the way

- A unity-gain resonator mixed with the dry tract (`(1−level)·t + level·r`) lowers every frequency
  except its centre, and so adds no peak: the measurement read 0 dB. The note adds to the tract instead.
- A saw at 110 Hz has harmonics only at multiples of 110 Hz; a test at 1 kHz measured nothing. Test
  at a harmonic (990 = 9 × 110).

## Cost (the FX as built: the airway at 48 kHz, nasal tract on)

- One sounding note: about 35% of a core (the same-session run; 47% for the instrument's voice, which
  is at 96 kHz). The machine was busy during these runs, so the absolute numbers move; the ratio is
  the thing to trust: about 1.4x.
- The 15.8% quoted earlier was measured with the nasal tract off. The nasal tract is back (the user's
  call: the no-nasal FX changed too much).
- Tried and dropped: refreshing the geometry's reciprocals every 4 samples. 1.10x faster, and the
  output differs by −19.5 dB from the exact one.
- Remaining options are structural: removing the trachea (the input enters at the pharynx, about 18%
  of the sections) is the one not yet asked for.

## Not done

- A plugin host run (no DAW here). The FX is in the release archives (`CHIMERA-FX.clap` and
  `CHIMERA-FX.vst3`, macOS and Linux; `macos/build.sh`, `linux/build.sh`), and CI validates both.
- The FX's AU (`CHIMERA-FX.component`, `aufx` `Chtr` `Chma`, `Info.fx.component.plist`): built in the
  macOS release and checked by `auval` in CI. An AU effect gets no MIDI, and clap-wrapper 0.3.1 has no
  music-effect type (`aumf`) that would take both audio and notes, so in an AU host the FX is the
  filter alone: no note resonance.
- Live MTS-ESP retune of the FX in a host: the code calls `retuning_as_ratio` per block, checked by
  reading only.
