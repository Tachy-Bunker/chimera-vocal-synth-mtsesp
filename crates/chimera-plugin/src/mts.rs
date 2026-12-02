//! MTS-ESP in the plugin: the client (the `mts-esp` crate, re-exported) and the MIDI Tuning Standard
//! SysEx message the host passes in, kept in a fixed buffer. What the plugin does with it is in
//! [`crate::retune`].

pub use mts_esp::*;

use nih_plug::prelude::SysExMessage;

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
