//! MTS-ESP: the whole client API (`vendor/mts-esp/libMTSClient.h`) as Rust, and the MIDI Tuning
//! Standard SysEx message the host passes in. What the plugin does with it is in [`crate::retune`].
//!
//! The client is ODDSound's C++ (0BSD). It loads `libMTS` when it's first used: nothing here
//! links against it, and with no master running every query gives 12-TET (or the local tuning a
//! SysEx set). The client isn't thread-safe: one thread at a time, which the plugin's audio thread
//! and nih-plug's plugin lock already guarantee.

use std::ffi::{CStr, c_char, c_int};
use std::ptr::NonNull;

use nih_plug::prelude::SysExMessage;

/// Opaque: the client is a C++ object behind a pointer.
#[repr(C)]
pub struct MTSClient {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn MTS_RegisterClient() -> *mut MTSClient;
    fn MTS_DeregisterClient(client: *mut MTSClient);
    fn MTS_HasMaster(client: *mut MTSClient) -> bool;
    fn MTS_Client_ShouldUpdateLibrary(client: *mut MTSClient) -> bool;
    fn MTS_ShouldFilterNote(client: *mut MTSClient, midinote: c_char, midichannel: c_char) -> bool;
    fn MTS_NoteToFrequency(client: *mut MTSClient, midinote: c_char, midichannel: c_char) -> f64;
    fn MTS_RetuningInSemitones(client: *mut MTSClient, midinote: c_char, midichannel: c_char) -> f64;
    fn MTS_RetuningAsRatio(client: *mut MTSClient, midinote: c_char, midichannel: c_char) -> f64;
    fn MTS_FrequencyToNote(client: *mut MTSClient, freq: f64, midichannel: c_char) -> c_char;
    fn MTS_FrequencyToNoteAndChannel(client: *mut MTSClient, freq: f64, midichannel: *mut c_char) -> c_char;
    fn MTS_GetScaleName(client: *mut MTSClient) -> *const c_char;
    fn MTS_GetPeriodRatio(client: *mut MTSClient) -> f64;
    fn MTS_GetPeriodSemitones(client: *mut MTSClient) -> f64;
    fn MTS_GetMapSize(client: *mut MTSClient) -> c_char;
    fn MTS_GetMapStartKey(client: *mut MTSClient) -> c_char;
    fn MTS_GetRefKey(client: *mut MTSClient) -> c_char;
    fn MTS_ParseMIDIDataU(client: *mut MTSClient, buffer: *const u8, len: c_int);
    fn MTS_ParseMIDIData(client: *mut MTSClient, buffer: *const c_char, len: c_int);
    fn MTS_HasReceivedMTSSysEx(client: *mut MTSClient) -> bool;
}

/// The channel argument: 0–15, or -1 when the caller doesn't know it (the client's own rule).
fn channel_arg(channel: Option<u8>) -> c_char {
    channel.map_or(-1, |c| (c & 15) as c_char)
}

/// A registered MTS-ESP client. Registration is the client's step 1; dropping it deregisters.
pub struct MtsClient {
    raw: NonNull<MTSClient>,
}

// The client is only ever used by one thread at a time (see the module docs), so moving it to
// the audio thread is sound.
unsafe impl Send for MtsClient {}

impl MtsClient {
    /// Register as a client. `None` only if the client couldn't be allocated.
    pub fn register() -> Option<Self> {
        // SAFETY: the client's constructor takes no arguments and returns an owned object
        NonNull::new(unsafe { MTS_RegisterClient() }).map(|raw| Self { raw })
    }

    fn ptr(&self) -> *mut MTSClient {
        self.raw.as_ptr()
    }

    /// Connected to a master plug-in (client step 9).
    pub fn has_master(&self) -> bool {
        unsafe { MTS_HasMaster(self.ptr()) }
    }

    /// The installed libMTS is older than this client and lacks some features (step 11).
    pub fn should_update_library(&self) -> bool {
        unsafe { MTS_Client_ShouldUpdateLibrary(self.ptr()) }
    }

    /// Whether the master leaves this key unmapped: a note-on for it should sound nothing (step 5).
    pub fn should_filter_note(&self, midi: u8, channel: Option<u8>) -> bool {
        unsafe { MTS_ShouldFilterNote(self.ptr(), midi as c_char, channel_arg(channel)) }
    }

    /// The tuned frequency of a MIDI note, in Hz (step 2).
    pub fn note_to_frequency(&self, midi: u8, channel: Option<u8>) -> f64 {
        unsafe { MTS_NoteToFrequency(self.ptr(), midi as c_char, channel_arg(channel)) }
    }

    /// The tuning as an offset from 12-TET at A4 = 440 Hz, in semitones (step 2).
    pub fn retuning_in_semitones(&self, midi: u8, channel: Option<u8>) -> f64 {
        unsafe { MTS_RetuningInSemitones(self.ptr(), midi as c_char, channel_arg(channel)) }
    }

    /// The tuning as a frequency ratio to 12-TET at A4 = 440 Hz (step 2). 1.0 means no change.
    pub fn retuning_as_ratio(&self, midi: u8, channel: Option<u8>) -> f64 {
        unsafe { MTS_RetuningAsRatio(self.ptr(), midi as c_char, channel_arg(channel)) }
    }

    /// The mapped key nearest a frequency (helper, step 12).
    pub fn frequency_to_note(&self, freq: f64, channel: Option<u8>) -> u8 {
        (unsafe { MTS_FrequencyToNote(self.ptr(), freq, channel_arg(channel)) }) as u8 & 127
    }

    /// The mapped key nearest a frequency, and the channel to send its note-on on (helper, step 12).
    pub fn frequency_to_note_and_channel(&self, freq: f64) -> (u8, u8) {
        let mut channel: c_char = 0;
        let note = unsafe { MTS_FrequencyToNoteAndChannel(self.ptr(), freq, &mut channel) };
        (note as u8 & 127, channel as u8 & 15)
    }

    /// The current scale's name, or "" if the client has none (step 10).
    pub fn scale_name(&self) -> String {
        let name = unsafe { MTS_GetScaleName(self.ptr()) };
        if name.is_null() {
            return String::new();
        }
        // SAFETY: the client returns a NUL-terminated string it owns, valid until the next call
        unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned()
    }

    /// The period as a frequency ratio: 2.0 unless the master says otherwise.
    pub fn period_ratio(&self) -> f64 {
        unsafe { MTS_GetPeriodRatio(self.ptr()) }
    }

    /// The period in semitones: 12.0 unless the master says otherwise.
    pub fn period_semitones(&self) -> f64 {
        unsafe { MTS_GetPeriodSemitones(self.ptr()) }
    }

    /// The keyboard map's size, or `None` if the master gives none.
    pub fn map_size(&self) -> Option<u8> {
        non_negative(unsafe { MTS_GetMapSize(self.ptr()) })
    }

    /// The keyboard map's first key, or `None` if the master gives none.
    pub fn map_start_key(&self) -> Option<u8> {
        non_negative(unsafe { MTS_GetMapStartKey(self.ptr()) })
    }

    /// The keyboard map's reference key, or `None` if the master gives none.
    pub fn ref_key(&self) -> Option<u8> {
        non_negative(unsafe { MTS_GetRefKey(self.ptr()) })
    }

    /// Feed a MIDI SysEx message (from `F0` to `F7`) to the local tuning. Any MTS format is read
    /// (step 8); other SysEx is ignored.
    pub fn parse_midi_data(&self, bytes: &[u8]) {
        unsafe { MTS_ParseMIDIDataU(self.ptr(), bytes.as_ptr(), bytes.len() as c_int) }
    }

    /// As [`Self::parse_midi_data`], for a buffer of signed bytes.
    pub fn parse_midi_data_signed(&self, bytes: &[i8]) {
        unsafe { MTS_ParseMIDIData(self.ptr(), bytes.as_ptr(), bytes.len() as c_int) }
    }

    /// Whether any MTS SysEx has set the local tuning (step 8).
    pub fn has_received_sysex(&self) -> bool {
        unsafe { MTS_HasReceivedMTSSysEx(self.ptr()) }
    }
}

fn non_negative(v: c_char) -> Option<u8> {
    (v >= 0).then_some(v as u8)
}

impl Drop for MtsClient {
    fn drop(&mut self) {
        // SAFETY: `raw` came from `MTS_RegisterClient` and is deregistered once
        unsafe { MTS_DeregisterClient(self.ptr()) }
    }
}

/// The longest SysEx message kept. A full MTS bulk dump is 408 bytes; a host's longer message is
/// dropped, which the client would not have read anyway.
pub const MAX_SYSEX: usize = 512;

/// A MIDI SysEx message, kept in a fixed buffer so receiving one allocates nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MtsSysEx {
    len: usize,
    bytes: [u8; MAX_SYSEX],
}

impl MtsSysEx {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl SysExMessage for MtsSysEx {
    type Buffer = [u8; MAX_SYSEX];

    fn from_buffer(buffer: &[u8]) -> Option<Self> {
        if buffer.len() > MAX_SYSEX || buffer.first() != Some(&0xF0) {
            return None;
        }
        let mut bytes = [0u8; MAX_SYSEX];
        bytes[..buffer.len()].copy_from_slice(buffer);
        Some(Self { len: buffer.len(), bytes })
    }

    fn to_buffer(self) -> (Self::Buffer, usize) {
        (self.bytes, self.len)
    }
}
