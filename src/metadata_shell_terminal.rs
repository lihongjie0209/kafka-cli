//! Native Unix line editing for metadata-shell's interactive session.
//!
//! Termios is restored on every ordinary return, input error, Ctrl-C and Ctrl-D.
//! The editor is independent of Java/JLine and reads only its own /dev/tty.

use std::{
    collections::VecDeque,
    fs::File,
    io::{Read, Write},
    os::fd::{AsRawFd, RawFd},
};

use unicode_width::UnicodeWidthChar;

use super::ReadCommand as Input;
use crate::error::{Error, Result};

struct Terminal {
    file: File,
    original: libc::termios,
}

impl Terminal {
    #[expect(
        unsafe_code,
        reason = "termios APIs operate on an owned /dev/tty descriptor; initialized data and return codes are checked"
    )]
    fn open() -> Result<Self> {
        let file = File::options().read(true).write(true).open("/dev/tty")?;
        let mut original = std::mem::MaybeUninit::<libc::termios>::uninit();
        if unsafe { libc::tcgetattr(file.as_raw_fd(), original.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let original = unsafe { original.assume_init() };
        let mut raw = original;
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
        raw.c_iflag &= !(libc::IXON | libc::ICRNL | libc::INLCR | libc::IGNCR);
        raw.c_cc[libc::VMIN] = 1;
        raw.c_cc[libc::VTIME] = 0;
        if unsafe { libc::tcsetattr(file.as_raw_fd(), libc::TCSANOW, &raw const raw) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(Self { file, original })
    }

    fn byte(&mut self) -> Result<Option<u8>> {
        let mut byte = [0_u8];
        loop {
            match self.file.read(&mut byte) {
                Ok(0) => return Ok(None),
                Ok(_) => return Ok(Some(byte[0])),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn sequence(&mut self) -> Result<Vec<u8>> {
        let mut sequence = Vec::new();
        while sequence.len() < 16 && ready(self.file.as_raw_fd())? {
            let Some(byte) = self.byte()? else {
                break;
            };
            sequence.push(byte);
            if sequence.len() >= 2 && (byte.is_ascii_alphabetic() || byte == b'~') {
                break;
            }
        }
        Ok(sequence)
    }

    fn character(&mut self, first: u8) -> Result<char> {
        let length = match first {
            0..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return Err(Error::Usage("invalid UTF-8 terminal input".into())),
        };
        let mut bytes = [0_u8; 4];
        bytes[0] = first;
        for byte in &mut bytes[1..length] {
            *byte = self
                .byte()?
                .ok_or_else(|| Error::Usage("truncated UTF-8 terminal input".into()))?;
        }
        std::str::from_utf8(&bytes[..length])
            .map_err(|_| Error::Usage("invalid UTF-8 terminal input".into()))?
            .chars()
            .next()
            .ok_or_else(|| Error::Usage("empty terminal character".into()))
    }
}

impl Drop for Terminal {
    #[expect(
        unsafe_code,
        reason = "restore the checked original termios before closing the owned descriptor"
    )]
    fn drop(&mut self) {
        unsafe {
            libc::tcsetattr(
                self.file.as_raw_fd(),
                libc::TCSANOW,
                &raw const self.original,
            );
        }
    }
}

#[expect(
    unsafe_code,
    reason = "poll receives one initialized pollfd pointing to a live owned tty descriptor"
)]
fn ready(fd: RawFd) -> Result<bool> {
    let mut descriptor = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        let result = unsafe { libc::poll(&raw mut descriptor, 1, 40) };
        if result >= 0 {
            return Ok(result > 0);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error.into());
        }
    }
}

#[derive(Default)]
struct Buffer {
    characters: Vec<char>,
    cursor: usize,
    bytes: usize,
}

impl Buffer {
    fn text(&self) -> String {
        self.characters.iter().collect()
    }

    fn replace(&mut self, text: &str) -> Result<()> {
        if text.len() > 1024 * 1024 {
            return Err(Error::Usage("shell input line exceeds 1 MiB".into()));
        }
        self.characters = text.chars().collect();
        self.cursor = self.characters.len();
        self.bytes = text.len();
        Ok(())
    }

    fn insert(&mut self, character: char) -> Result<()> {
        if self.bytes + character.len_utf8() > 1024 * 1024 {
            return Err(Error::Usage("shell input line exceeds 1 MiB".into()));
        }
        self.characters.insert(self.cursor, character);
        self.cursor += 1;
        self.bytes += character.len_utf8();
        Ok(())
    }

    fn delete(&mut self) {
        if self.cursor < self.characters.len() {
            self.bytes -= self.characters.remove(self.cursor).len_utf8();
        }
    }

    fn redraw(&self, out: &mut impl Write) -> Result<()> {
        write!(out, "\r\x1b[2K>> {}", self.text())?;
        let remaining = self.characters[self.cursor..]
            .iter()
            .map(|ch| ch.width().unwrap_or(0))
            .sum::<usize>();
        if remaining > 0 {
            write!(out, "\x1b[{remaining}D")?;
        }
        out.flush()?;
        Ok(())
    }
}

/// Reads one edited command, with the same 500-entry session history as the shell.
#[expect(
    clippy::too_many_lines,
    reason = "one key-dispatch loop centralizes tty restoration and bounded editing"
)]
pub(super) fn read_line(
    history: &VecDeque<String>,
    complete: impl Fn(&str) -> Vec<String>,
    out: &mut impl Write,
) -> Result<Input> {
    let mut terminal = Terminal::open()?;
    let mut buffer = Buffer::default();
    let mut index = history.len();
    let mut draft = String::new();
    let mut paste = false;
    loop {
        let Some(byte) = terminal.byte()? else {
            return Ok(Input::Eof);
        };
        if paste && matches!(byte, b'\n' | b'\r' | b'\t') {
            buffer.insert(' ')?;
        } else {
            match byte {
                b'\r' | b'\n' => {
                    writeln!(out)?;
                    return Ok(Input::Line(buffer.text()));
                }
                3 => {
                    writeln!(out, "^C")?;
                    return Ok(Input::Interrupted);
                }
                4 if buffer.characters.is_empty() => {
                    writeln!(out)?;
                    return Ok(Input::Eof);
                }
                4 => buffer.delete(),
                1 => buffer.cursor = 0,
                5 => buffer.cursor = buffer.characters.len(),
                11 => {
                    buffer.characters.truncate(buffer.cursor);
                    buffer.bytes = buffer.text().len();
                }
                21 => {
                    buffer.characters.drain(..buffer.cursor);
                    buffer.cursor = 0;
                    buffer.bytes = buffer.text().len();
                }
                23 => {
                    let end = buffer.cursor;
                    while buffer.cursor > 0 && buffer.characters[buffer.cursor - 1].is_whitespace()
                    {
                        buffer.cursor -= 1;
                    }
                    while buffer.cursor > 0 && !buffer.characters[buffer.cursor - 1].is_whitespace()
                    {
                        buffer.cursor -= 1;
                    }
                    buffer.characters.drain(buffer.cursor..end);
                    buffer.bytes = buffer.text().len();
                }
                8 | 127 => {
                    if buffer.cursor > 0 {
                        buffer.cursor -= 1;
                        buffer.delete();
                    }
                }
                b'\t' => {
                    let candidates = complete(&buffer.text());
                    if candidates.len() == 1 {
                        buffer.replace(&candidates[0])?;
                    } else if !candidates.is_empty() {
                        writeln!(out, "\n{}", candidates.join("  "))?;
                    }
                }
                27 => {
                    let sequence = terminal.sequence()?;
                    match sequence.as_slice() {
                        b"[A" | b"OA" => {
                            if index > 0 {
                                if index == history.len() {
                                    draft = buffer.text();
                                }
                                index -= 1;
                                buffer.replace(&history[index])?;
                            }
                        }
                        b"[B" | b"OB" => {
                            if index < history.len() {
                                index += 1;
                                buffer.replace(history.get(index).unwrap_or(&draft))?;
                            }
                        }
                        b"[C" | b"OC" => {
                            if buffer.cursor < buffer.characters.len() {
                                buffer.cursor += 1;
                            }
                        }
                        b"[D" | b"OD" => buffer.cursor = buffer.cursor.saturating_sub(1),
                        b"[H" | b"OH" | b"[1~" | b"[7~" => buffer.cursor = 0,
                        b"[F" | b"OF" | b"[4~" | b"[8~" => buffer.cursor = buffer.characters.len(),
                        b"[3~" => buffer.delete(),
                        b"[200~" => paste = true,
                        b"[201~" => paste = false,
                        _ => {}
                    }
                }
                0..=31 => {}
                _ => {
                    let character = terminal.character(byte)?;
                    buffer.insert(character)?;
                }
            }
        }
        buffer.redraw(out)?;
    }
}
