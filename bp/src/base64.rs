const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const LINE: usize = 1024;
pub const BYTES_PER_LINE: usize = LINE / 4 * 3;
const BITS_PER_CHAR: usize = 6;
const BITS_PER_BYTE: usize = 8;
const CHARS_PER_BLOCK: usize = 8;
const BYTES_PER_BLOCK: usize = CHARS_PER_BLOCK * BITS_PER_CHAR / BITS_PER_BYTE;
const INVALID: u8 = 0xFF;
const PAD: u8 = b'=';
const DECODE: [u8; 256] = decode_table();

const fn decode_table() -> [u8; 256] {
    let mut table = [INVALID; 256];
    let mut i = 0;
    while i < ALPHABET.len() {
        table[ALPHABET[i] as usize] = i as u8;
        i += 1;
    }
    table
}

pub fn encode(bytes: &[u8]) -> String {
    let length = bytes.len().div_ceil(3) * 4;
    let mut text = Vec::with_capacity(length);
    let (blocks, rest) = bytes.as_chunks::<BYTES_PER_BLOCK>();
    for block in blocks {
        text.extend_from_slice(&encode_block(block));
    }
    if !rest.is_empty() {
        let mut last = [0; BYTES_PER_BLOCK];
        last[..rest.len()].copy_from_slice(rest);
        text.extend_from_slice(&encode_block(&last)[..(rest.len() * BITS_PER_BYTE).div_ceil(BITS_PER_CHAR)]);
        text.resize(length, PAD);
    }
    String::from_utf8(text).unwrap_or_default()
}

fn encode_block(block: &[u8; BYTES_PER_BLOCK]) -> [u8; CHARS_PER_BLOCK] {
    let bits = block.iter().fold(0, |bits, &byte| bits << BITS_PER_BYTE | u64::from(byte));
    std::array::from_fn(|at| ALPHABET[(bits >> (BITS_PER_CHAR * (CHARS_PER_BLOCK - 1 - at))) as usize & 63])
}

pub fn bytes<'a>(lines: impl Iterator<Item = &'a str> + Clone) -> Option<Vec<u8>> {
    let chars: usize = lines.clone().map(str::len).sum();
    let mut bytes = Vec::with_capacity(chars / CHARS_PER_BLOCK * BYTES_PER_BLOCK + BYTES_PER_BLOCK);
    let mut block = Block::default();
    for line in lines {
        block.read(line.as_bytes(), &mut bytes)?;
    }
    block.finish(&mut bytes);
    Some(bytes)
}

#[derive(Default)]
pub struct Tally {
    chars: u64,
    padded: bool,
    unread: bool,
}

impl Tally {
    pub fn line(&mut self) {
        self.padded = false;
    }

    pub fn read(&mut self, text: &[u8]) {
        if self.padded || self.unread {
            return;
        }
        if text.iter().all(|&byte| DECODE[usize::from(byte)] != INVALID) {
            self.chars += text.len() as u64;
            return;
        }
        for &byte in text {
            if byte == PAD {
                self.padded = true;
                return;
            }
            if byte.is_ascii_whitespace() {
                continue;
            }
            if DECODE[usize::from(byte)] == INVALID {
                self.unread = true;
                return;
            }
            self.chars += 1;
        }
    }

    pub fn bytes(&self) -> Option<u64> {
        (!self.unread).then_some(self.chars * BITS_PER_CHAR as u64 / BITS_PER_BYTE as u64)
    }
}

#[derive(Default)]
struct Block {
    bits: u64,
    held: usize,
}

impl Block {
    fn read(&mut self, mut line: &[u8], bytes: &mut Vec<u8>) -> Option<()> {
        loop {
            if self.held == 0 {
                line = whole_blocks(line, bytes);
            }
            let Some((&byte, rest)) = line.split_first() else {
                return Some(());
            };
            if byte == PAD {
                return Some(());
            }
            line = rest;
            if !byte.is_ascii_whitespace() {
                self.hold(DECODE[usize::from(byte)], bytes)?;
            }
        }
    }

    fn hold(&mut self, value: u8, bytes: &mut Vec<u8>) -> Option<()> {
        if value == INVALID {
            return None;
        }
        self.bits = (self.bits << BITS_PER_CHAR) | u64::from(value);
        self.held += 1;
        if self.held == CHARS_PER_BLOCK {
            put(self.bits, BYTES_PER_BLOCK, bytes);
            *self = Block::default();
        }
        Some(())
    }

    fn finish(self, bytes: &mut Vec<u8>) {
        put(self.bits << (BITS_PER_CHAR * (CHARS_PER_BLOCK - self.held)), self.held * BITS_PER_CHAR / BITS_PER_BYTE, bytes);
    }
}

fn whole_blocks<'a>(line: &'a [u8], bytes: &mut Vec<u8>) -> &'a [u8] {
    let mut read = 0;
    for block in line.as_chunks::<CHARS_PER_BLOCK>().0 {
        let values = block.map(|byte| DECODE[usize::from(byte)]);
        if values.contains(&INVALID) {
            break;
        }
        put(values.iter().fold(0, |bits, &value| (bits << BITS_PER_CHAR) | u64::from(value)), BYTES_PER_BLOCK, bytes);
        read += CHARS_PER_BLOCK;
    }
    &line[read..]
}

fn put(block: u64, count: usize, bytes: &mut Vec<u8>) {
    let all = block.to_be_bytes();
    bytes.extend_from_slice(&all[all.len() - BYTES_PER_BLOCK..][..count]);
}
