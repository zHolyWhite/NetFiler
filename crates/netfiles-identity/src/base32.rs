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

fn symbol(bits: u32) -> char {
    char::from(ALPHABET[(bits & SYMBOL_MASK) as usize])
}

#[cfg(test)]
mod tests {
    use super::encode_unpadded;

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
        }
    }
}
