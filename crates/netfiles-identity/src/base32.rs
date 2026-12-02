const SYMBOLS_PER_GROUP: usize = 4;
const GROUP_SEPARATOR: char = '-';
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const BITS_PER_SYMBOL: u32 = 5;
const SYMBOL_MASK: u32 = 0b1_1111;

pub fn encode_unpadded(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let mut buffer: u32 = 0;
    let mut buffered_bits: u32 = 0;
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        buffered_bits += 8;
        while buffered_bits >= BITS_PER_SYMBOL {
            buffered_bits -= BITS_PER_SYMBOL;
            encoded.push(symbol(buffer >> buffered_bits));
        }
    }
    if buffered_bits > 0 {
        encoded.push(symbol(buffer << (BITS_PER_SYMBOL - buffered_bits)));
    }
    encoded
}

pub fn grouped(encoded: &str) -> String {
    let mut text = String::with_capacity(encoded.len() * 5 / 4);
    for (index, symbol) in encoded.chars().enumerate() {
        if index > 0 && index % SYMBOLS_PER_GROUP == 0 {
            text.push(GROUP_SEPARATOR);
        }
        text.push(symbol);
    }
    text
}

pub fn ungrouped(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|c| *c != GROUP_SEPARATOR)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

pub fn decode_unpadded(text: &str) -> Option<Vec<u8>> {
    let mut decoded = Vec::with_capacity(text.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut buffered_bits: u32 = 0;
    for symbol in text.bytes() {
        let value = ALPHABET.iter().position(|&known| known == symbol)?;
        buffer = ((buffer << BITS_PER_SYMBOL) | value as u32) & 0xFFFF;
        buffered_bits += BITS_PER_SYMBOL;
        if buffered_bits >= 8 {
            buffered_bits -= 8;
            decoded.push((buffer >> buffered_bits) as u8);
        }
    }
    let leftover = buffer & ((1 << buffered_bits) - 1);
    (buffered_bits < BITS_PER_SYMBOL && leftover == 0).then_some(decoded)
}

fn symbol(bits: u32) -> char {
    char::from(ALPHABET[(bits & SYMBOL_MASK) as usize])
}

#[cfg(test)]
mod tests {
    use super::{decode_unpadded, encode_unpadded};

    #[test]
    fn matches_rfc4648_vectors_without_padding() {
        let vectors = [
            ("", ""),
            ("f", "MY"),
            ("fo", "MZXQ"),
            ("foo", "MZXW6"),
            ("foob", "MZXW6YQ"),
            ("fooba", "MZXW6YTB"),
            ("foobar", "MZXW6YTBOI"),
        ];
        for (input, expected) in vectors {
            assert_eq!(encode_unpadded(input.as_bytes()), expected);
            assert_eq!(decode_unpadded(expected).unwrap(), input.as_bytes());
        }
    }

    #[test]
    fn rejects_unknown_symbols_and_non_canonical_endings() {
        assert_eq!(decode_unpadded("MZ1W"), None);
        assert_eq!(decode_unpadded("mzxq"), None);
        assert_eq!(decode_unpadded("MZ"), None);
        assert_eq!(decode_unpadded("M"), None);
    }
}
