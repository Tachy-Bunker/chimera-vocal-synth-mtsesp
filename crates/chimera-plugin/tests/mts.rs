//! The MTS-ESP client (ODDSound's C++, vendored) through `chimera_plugin::mts`, with no master
//! running: 12-TET, and the local tuning a MIDI Tuning Standard SysEx sets.
use chimera_plugin::mts::{MAX_SYSEX, MtsClient, MtsSysEx};
use nih_plug::prelude::SysExMessage;

/// A MIDI Tuning Standard "Scale/Octave Tuning, 1 byte" message (sub-ID 0x05, non-realtime): the
/// twelve pitch classes from C, each 64 + cents, with a 16-byte name.
fn scale_octave(name: &str, cents: [i32; 12]) -> Vec<u8> {
    let mut m = vec![0xF0, 0x7E, 0x7F, 0x08, 0x05, 0x00, 0x00];
    let mut name = name.as_bytes().to_vec();
    name.resize(16, b' ');
    m.extend(name);
    m.extend(cents.iter().map(|c| (64 + c) as u8));
    m.push(0xF7);
    m
}

/// The client, if no master is running. With one (a host with MTS-ESP Mini, say), the local tuning
/// isn't in use, so these tests skip.
fn no_master() -> Option<MtsClient> {
    let c = MtsClient::register()?;
    if c.has_master() {
        eprintln!("a master is running: this test assumes none, and is skipped");
        return None;
    }
    Some(c)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn with_no_master_the_client_is_twelve_tet() {
    let Some(c) = no_master() else { return };
    assert!(!c.has_master());
    assert!(!c.should_update_library(), "no libMTS, so no version to be older than this client's");
    assert!(!c.should_filter_note(60, Some(0)));
    assert!(!c.should_filter_note(60, None));
    assert_eq!(c.retuning_as_ratio(60, Some(0)), 1.0);
    assert!(close(c.retuning_in_semitones(69, None), 0.0));
    assert!((c.note_to_frequency(69, None) - 440.0).abs() < 1e-9);
    assert_eq!(c.period_ratio(), 2.0);
    assert_eq!(c.period_semitones(), 12.0);
    assert_eq!((c.map_size(), c.map_start_key(), c.ref_key()), (None, None, None));
    assert!(!c.has_received_sysex());
    assert_eq!(c.frequency_to_note(440.0, None), 69);
    assert_eq!(c.frequency_to_note_and_channel(440.0).0, 69);
}

#[test]
fn a_scale_octave_sysex_retunes_the_local_tuning_in_every_octave() {
    let Some(c) = no_master() else { return };
    let mut cents = [0; 12];
    cents[9] = 50; // A is half a semitone up
    c.parse_midi_data(&scale_octave("Quarter A      ", cents));

    assert!(c.has_received_sysex());
    assert!(close(c.retuning_in_semitones(69, None), 0.5), "A4 {}", c.retuning_in_semitones(69, None));
    assert!(close(c.retuning_in_semitones(81, None), 0.5), "A5 {}", c.retuning_in_semitones(81, None));
    assert!(close(c.retuning_in_semitones(70, None), 0.0), "B-flat is untouched");
    assert!((c.retuning_as_ratio(69, None) - 2f64.powf(0.5 / 12.0)).abs() < 1e-9);
    assert!((c.note_to_frequency(69, None) - 440.0 * 2f64.powf(0.5 / 12.0)).abs() < 1e-6);
    assert_eq!(c.scale_name().trim_end(), "Quarter A");
}

#[test]
fn a_later_sysex_replaces_the_local_tuning() {
    let Some(c) = no_master() else { return };
    let mut cents = [0; 12];
    cents[0] = 50; // a SysEx byte is 7 bits: at most +63 cents
    c.parse_midi_data(&scale_octave("Up", cents));
    assert!(close(c.retuning_in_semitones(60, None), 0.5));
    c.parse_midi_data(&scale_octave("Flat", [0; 12]));
    assert!(close(c.retuning_in_semitones(60, None), 0.0));
}

#[test]
fn the_sysex_bytes_are_kept_as_sent_and_too_long_or_not_sysex_is_dropped() {
    let msg = scale_octave("Keep", [0; 12]);
    let kept = MtsSysEx::from_buffer(&msg).expect("an MTS message is kept");
    assert_eq!(kept.bytes(), &msg[..]);
    assert_eq!(kept.to_buffer().1, msg.len());
    assert!(MtsSysEx::from_buffer(&[0x90, 60, 100]).is_none(), "a note-on is not SysEx");
    assert!(MtsSysEx::from_buffer(&vec![0xF0; MAX_SYSEX + 1]).is_none(), "longer than the fixed buffer");
}

#[test]
fn registering_and_dropping_clients_repeatedly_is_clean() {
    for _ in 0..8 {
        let c = MtsClient::register().expect("the client registers");
        let _ = c.has_master();
    }
}
