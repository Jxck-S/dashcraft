//! CRC-32C (Castagnoli, reflected polynomial `0x82F63B78`), used by XPress9 block headers.

const POLY: u32 = 0x82F6_3B78;

const fn make_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ POLY
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

static TABLE: [u32; 256] = make_table();

/// Standard CRC-32C of `data` (initial value and final XOR `0xFFFF_FFFF`).
pub(crate) fn crc32c(data: &[u8]) -> u32 {
    crc32c_update(0, data)
}

/// Continues a CRC-32C: `crc32c_update(crc32c(a), b) == crc32c(a ++ b)` (the reference
/// library's `Xpress9Crc32 (data, size, crc)`).
pub(crate) fn crc32c_update(crc: u32, data: &[u8]) -> u32 {
    let mut crc = !crc;
    for &byte in data {
        crc = (crc >> 8) ^ TABLE[usize::from((crc as u8) ^ byte)];
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_standard_check_value() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
        assert_eq!(crc32c(b""), 0);
    }

    #[test]
    fn matches_reference_library_values() {
        // Table entries and header checksum of the reference library's `Xpress9Crc32`.
        assert_eq!(TABLE[1], 0xF26B_8303);
        assert_eq!(TABLE[2], 0xE13B_70F7);
        assert_eq!(TABLE[128], 0x82F6_3B78);
        assert_eq!(TABLE[255], 0xAD7D_5351);
        let mut header = [0u8; 28];
        header[..4].copy_from_slice(&0x4E86_D72Au32.to_le_bytes());
        assert_eq!(crc32c(&header), 0xC980_6D35);
        assert_eq!(
            crc32c_update(crc32c(b"1234"), b"56789"),
            crc32c(b"123456789")
        );
    }
}
