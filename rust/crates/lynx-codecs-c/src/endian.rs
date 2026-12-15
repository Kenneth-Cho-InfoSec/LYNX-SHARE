//! Endian conversion helpers (`common_utils.c`):
//! `WavpackLittleEndianToNative`, `WavpackNativeToLittleEndian`,
//! `WavpackBigEndianToNative`, `WavpackNativeToBigEndian`.
//!
//! Format string: `D` = 8-byte word, `L` = 4-byte, `S` = 2-byte, a digit
//! skips that many bytes, any other byte is ignored, as in C. One
//! difference: C walks off the end of the buffer (UB) when the remaining
//! bytes cannot hold the next word; here conversion stops and the tail is
//! left untouched, so no input can panic or read out of bounds.

#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    Little,
    Big,
    Native,
}

fn native_order() -> Order {
    if cfg!(target_endian = "little") {
        Order::Little
    } else {
        Order::Big
    }
}

fn resolve(order: Order) -> Order {
    if order == Order::Native {
        native_order()
    } else {
        order
    }
}

fn read_word(bytes: &[u8], order: Order) -> u64 {
    let order = resolve(order);
    let mut value = 0u64;
    for (i, &b) in bytes.iter().enumerate() {
        let shift = match order {
            Order::Little => i * 8,
            Order::Big => (bytes.len() - 1 - i) * 8,
            Order::Native => unreachable!(),
        };
        value |= (b as u64) << shift;
    }
    value
}

fn write_word(value: u64, out: &mut [u8], order: Order) {
    let order = resolve(order);
    let len = out.len();
    for (i, slot) in out.iter_mut().enumerate() {
        let shift = match order {
            Order::Little => i * 8,
            Order::Big => (len - 1 - i) * 8,
            Order::Native => unreachable!(),
        };
        *slot = (value >> shift) as u8;
    }
}

fn convert(data: &mut [u8], format: &[u8], src: Order, dst: Order) {
    let mut pos = 0usize;
    for &token in format {
        let width = match token {
            b'D' => 8,
            b'L' => 4,
            b'S' => 2,
            b'0'..=b'9' => {
                pos = pos.saturating_add((token - b'0') as usize).min(data.len());
                continue;
            }
            _ => continue,
        };
        if pos + width > data.len() {
            return;
        }
        let value = read_word(&data[pos..pos + width], src);
        write_word(value, &mut data[pos..pos + width], dst);
        pos += width;
    }
}

/// `WavpackLittleEndianToNative()`.
pub fn little_endian_to_native(data: &mut [u8], format: &[u8]) {
    convert(data, format, Order::Little, Order::Native);
}

/// `WavpackNativeToLittleEndian()`.
pub fn native_to_little_endian(data: &mut [u8], format: &[u8]) {
    convert(data, format, Order::Native, Order::Little);
}

/// `WavpackBigEndianToNative()`.
pub fn big_endian_to_native(data: &mut [u8], format: &[u8]) {
    convert(data, format, Order::Big, Order::Native);
}

/// `WavpackNativeToBigEndian()`.
pub fn native_to_big_endian(data: &mut [u8], format: &[u8]) {
    convert(data, format, Order::Native, Order::Big);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn little_to_native_words() {
        // LE bytes of 0x1234 / 0x12345678 / 0x0102030405060708.
        let mut data = [0x34u8, 0x12, 0x78, 0x56, 0x34, 0x12, 0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01];
        little_endian_to_native(&mut data, b"SLD");
        let mut expected = Vec::new();
        expected.extend(0x1234u16.to_ne_bytes());
        expected.extend(0x12345678u32.to_ne_bytes());
        expected.extend(0x0102030405060708u64.to_ne_bytes());
        assert_eq!(data, expected.as_slice());
    }

    #[test]
    fn big_to_native_words() {
        let mut data = [0x12u8, 0x34, 0x12, 0x34, 0x56, 0x78];
        big_endian_to_native(&mut data, b"SL");
        let mut expected = Vec::new();
        expected.extend(0x1234u16.to_ne_bytes());
        expected.extend(0x12345678u32.to_ne_bytes());
        assert_eq!(data, expected.as_slice());
    }

    #[test]
    fn native_to_little_and_big() {
        let mut data = Vec::new();
        data.extend(0x1234u16.to_ne_bytes());
        data.extend(0x12345678u32.to_ne_bytes());
        let native = data.clone();

        let mut le = native.clone();
        native_to_little_endian(&mut le, b"SL");
        assert_eq!(le, [0x34, 0x12, 0x78, 0x56, 0x34, 0x12].as_slice());

        let mut be = native;
        native_to_big_endian(&mut be, b"SL");
        assert_eq!(be, [0x12, 0x34, 0x12, 0x34, 0x56, 0x78].as_slice());
    }

    #[test]
    fn round_trips_are_identity() {
        let original: Vec<u8> = (0..32u8).collect();
        let mut data = original.clone();
        little_endian_to_native(&mut data, b"DLS2D");
        native_to_little_endian(&mut data, b"DLS2D");
        assert_eq!(data, original);

        let mut data = original.clone();
        big_endian_to_native(&mut data, b"DLS2D");
        native_to_big_endian(&mut data, b"DLS2D");
        assert_eq!(data, original);
    }

    #[test]
    fn digit_skip_and_unknown_tokens() {
        // Leading digit + unknown byte: the first 2 bytes stay untouched.
        let mut data = [0xAAu8, 0xBB, 0x34, 0x12, 0xCC];
        little_endian_to_native(&mut data, b"2xS");
        assert_eq!(&data[..2], &[0xAA, 0xBB]);
        assert_eq!(&data[2..4], &0x1234u16.to_ne_bytes());
        assert_eq!(data[4], 0xCC);
        // Digit 0 skips nothing; trailing digit past the end is clamped.
        little_endian_to_native(&mut data, b"9");
        assert_eq!(&data[..2], &[0xAA, 0xBB]);
    }

    #[test]
    fn truncated_tail_left_untouched() {
        // "L" needs 4 bytes; only 2 available: unchanged, no panic.
        let mut data = [0x34u8, 0x12];
        little_endian_to_native(&mut data, b"L");
        assert_eq!(data, [0x34, 0x12]);
        // "SL" on 3 bytes: S converts, L is truncated and left alone.
        let mut data = [0x34u8, 0x12, 0xFF];
        little_endian_to_native(&mut data, b"SL");
        assert_eq!(&data[..2], &0x1234u16.to_ne_bytes());
        assert_eq!(data[2], 0xFF);
        // Empty format / empty data are no-ops.
        let mut data = [1u8, 2, 3];
        native_to_big_endian(&mut data, b"");
        assert_eq!(data, [1, 2, 3]);
        native_to_big_endian(&mut [], b"DLS");
    }
}
