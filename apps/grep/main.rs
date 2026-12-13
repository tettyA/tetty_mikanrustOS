#![no_std]
#![no_main]

use core::ffi::{c_char, CStr};
use core::panic::PanicInfo;
use syscall::{exit, print, sys_open_file, sys_read_file, O_RDONLY};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {}
}

struct LineReader {
    fd: i32,
    buf: [u8; 256],
    pos: usize,
    len: usize,
    eof: bool,
}

impl LineReader {
    fn new(fd: i32) -> Self {
        Self {
            fd,
            buf: [0; 256],
            pos: 0,
            len: 0,
            eof: false,
        }
    }

    /// 次の 1 行（末尾の '\n' を含む）を out に読み込む。EOF で 0 バイトなら None。
    fn read_line(&mut self, out: &mut [u8]) -> Option<usize> {
        let mut out_len = 0;
        loop {
            if self.pos >= self.len {
                if self.eof {
                    break;
                }
                let res = sys_read_file(self.fd, self.buf.as_mut_ptr(), self.buf.len());
                if res.error != 0 || res.value == 0 {
                    self.eof = true;
                    break;
                }
                self.pos = 0;
                self.len = res.value as usize;
            }

            let b = self.buf[self.pos];
            self.pos += 1;
            if out_len < out.len() {
                out[out_len] = b;
                out_len += 1;
            }
            if b == b'\n' {
                break;
            }
        }
        if out_len == 0 {
            None
        } else {
            Some(out_len)
        }
    }
}

#[derive(Clone, Copy)]
enum Atom<'a> {
    Any,
    Literal(u8),
    Digit,
    Word,
    Space,
    Class { negate: bool, spec: &'a [u8] },
}

impl Atom<'_> {
    fn matches(&self, ch: u8) -> bool {
        match *self {
            Atom::Any => true,
            Atom::Literal(c) => ch == c,
            Atom::Digit => ch.is_ascii_digit(),
            Atom::Word => ch.is_ascii_alphanumeric() || ch == b'_',
            Atom::Space => ch == b' ' || ch == b'\t',
            Atom::Class { negate, spec } => {
                let mut matched = false;
                let mut i = 0;
                while i < spec.len() {
                    if i + 2 < spec.len() && spec[i + 1] == b'-' {
                        if spec[i] <= ch && ch <= spec[i + 2] {
                            matched = true;
                            break;
                        }
                        i += 3;
                    } else {
                        if ch == spec[i] {
                            matched = true;
                            break;
                        }
                        i += 1;
                    }
                }
                if negate {
                    !matched
                } else {
                    matched
                }
            }
        }
    }
}

fn parse_atom(pat: &[u8]) -> (Atom<'_>, &[u8]) {
    match pat[0] {
        b'.' => (Atom::Any, &pat[1..]),
        b'\\' => {
            if pat.len() >= 2 {
                let atom = match pat[1] {
                    b'd' => Atom::Digit,
                    b'w' => Atom::Word,
                    b's' => Atom::Space,
                    c => Atom::Literal(c),
                };
                (atom, &pat[2..])
            } else {
                (Atom::Literal(b'\\'), &[])
            }
        }
        b'[' => {
            let mut i = 1;
            let negate = pat.get(i) == Some(&b'^');
            if negate {
                i += 1;
            }
            let start = i;
            if i < pat.len() && pat[i] == b']' {
                i += 1;
            }
            while i < pat.len() && pat[i] != b']' {
                i += 1;
            }
            if i < pat.len() {
                (
                    Atom::Class {
                        negate,
                        spec: &pat[start..i],
                    },
                    &pat[i + 1..],
                )
            } else {
                (Atom::Literal(b'['), &pat[1..])
            }
        }
        c => (Atom::Literal(c), &pat[1..]),
    }
}

fn match_repeat(
    atom: Atom<'_>,
    min: usize,
    max: Option<usize>,
    rest_pat: &[u8],
    text: &[u8],
) -> bool {
    let limit = match max {
        Some(m) => m.min(text.len()),
        None => text.len(),
    };
    let mut max_match = 0;
    while max_match < limit && atom.matches(text[max_match]) {
        max_match += 1;
    }
    if max_match < min {
        return false;
    }
    for n in (min..=max_match).rev() {
        if match_here(rest_pat, &text[n..]) {
            return true;
        }
    }
    false
}

fn match_here(pat: &[u8], text: &[u8]) -> bool {
    if pat.is_empty() {
        return true;
    }
    if pat == b"$" {
        return text.is_empty();
    }

    let (atom, after_atom) = parse_atom(pat);
    match after_atom.first() {
        Some(&b'*') => match_repeat(atom, 0, None, &after_atom[1..], text),
        Some(&b'+') => match_repeat(atom, 1, None, &after_atom[1..], text),
        Some(&b'?') => match_repeat(atom, 0, Some(1), &after_atom[1..], text),
        _ => !text.is_empty() && atom.matches(text[0]) && match_here(after_atom, &text[1..]),
    }
}

fn regex_search(pattern: &[u8], line: &[u8]) -> bool {
    let text = line.strip_suffix(b"\n").unwrap_or(line);
    let text = text.strip_suffix(b"\r").unwrap_or(text);

    if let Some(pat) = pattern.strip_prefix(b"^") {
        return match_here(pat, text);
    }

    for start in 0..=text.len() {
        if match_here(pattern, &text[start..]) {
            return true;
        }
    }
    false
}

#[no_mangle]
pub unsafe extern "C" fn main(argc: i32, argv: *const *const u8) -> ! {
    let prog = if argc >= 1 {
        CStr::from_ptr(*argv as *const c_char)
            .to_str()
            .unwrap_or("grep")
    } else {
        "grep"
    };

    if argc < 3 {
        print("Usage: ");
        print(prog);
        print(" <pattern> <file>\n");
        exit(1);
    }

    let pattern = CStr::from_ptr(*argv.add(1) as *const c_char).to_bytes();
    let path = match CStr::from_ptr(*argv.add(2) as *const c_char).to_str() {
        Ok(s) => s,
        Err(_) => {
            print("invalid path\n");
            exit(1);
        }
    };

    let res = sys_open_file(path, O_RDONLY);
    if res.error != 0 {
        print("failed to open: ");
        print(path);
        print("\n");
        exit(1);
    }
    let fd = res.value as i32;

    let mut reader = LineReader::new(fd);
    let mut line = [0u8; 256];
    while let Some(len) = reader.read_line(&mut line) {
        if regex_search(pattern, &line[..len]) {
            if let Ok(s) = core::str::from_utf8(&line[..len]) {
                print(s);
            }
            if !line[..len].ends_with(b"\n") {
                print("\n");
            }
        }
    }

    exit(0);
}
