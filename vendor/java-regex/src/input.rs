//! Text coordinates for legacy scalar APIs and checked Java UTF-16 APIs.
use alloc::string::String;

#[derive(Clone, Copy)]
pub(crate) enum Input<'a> {
    Scalars(&'a [char]),
    Utf16(&'a [u16]),
}

impl Input<'_> {
    pub fn len(self) -> usize {
        match self {
            Self::Scalars(text) => text.len(),
            Self::Utf16(text) => text.len(),
        }
    }

    pub fn is_utf16(self) -> bool {
        matches!(self, Self::Utf16(_))
    }

    /// One storage unit, without pairing. Used by exact backreferences.
    pub fn unit(self, index: usize) -> u32 {
        match self {
            Self::Scalars(text) => text.get(index).map_or(u32::MAX, |ch| *ch as u32),
            Self::Utf16(text) => text.get(index).map_or(u32::MAX, |ch| u32::from(*ch)),
        }
    }

    pub fn codepoint(self, index: usize) -> u32 {
        let first = self.unit(index);
        if self.is_utf16() && (0xd800..=0xdbff).contains(&first) {
            let second = self.unit(index.saturating_add(1));
            if (0xdc00..=0xdfff).contains(&second) {
                return 0x10000 + ((first - 0xd800) << 10) + second - 0xdc00;
            }
        }
        first
    }

    pub fn next(self, index: usize) -> usize {
        let width = if self.is_utf16()
            && self.codepoint(index) > 0xffff
            && self.codepoint(index) <= 0x10ffff
        {
            2
        } else {
            1
        };
        index.saturating_add(width)
    }

    pub fn previous(self, index: usize) -> usize {
        let previous = index.saturating_sub(1);
        if self.is_utf16()
            && index >= 2
            && (0xdc00..=0xdfff).contains(&self.unit(previous))
            && (0xd800..=0xdbff).contains(&self.unit(previous - 1))
        {
            previous - 1
        } else {
            previous
        }
    }

    /// Unlike codepoint(previous(index)), this never pairs across index.
    pub fn before(self, index: usize) -> u32 {
        let previous = self.previous(index);
        if previous + 1 < index {
            self.codepoint(previous)
        } else {
            self.unit(previous)
        }
    }
}

/// Java UTF-8 CharsetEncoder's default replacement for an unpaired surrogate
/// is ASCII '?', not Rust from_utf16_lossy's U+FFFD. Keep units until this final
/// rendering boundary so pairing is never lost inside matching/splitting.
pub(crate) fn java_utf8(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .map(|unit| unit.unwrap_or('?'))
        .collect()
}
