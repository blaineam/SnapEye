//! Embedded fonts in a PowerPoint file. PowerPoint stores them as `.fntdata`, which is an Embedded
//! OpenType (EOT) wrapper around a TrueType font, optionally XOR-obfuscated; Google Slides and others
//! store the plain font. Compressed (MicroType Express) data is not decodable here and is reported.

#[derive(Debug, PartialEq, Eq)]
pub enum FontData {
    Font(Vec<u8>),
    /// MicroType Express compression: not supported.
    Compressed,
    Invalid,
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn is_sfnt(b: &[u8]) -> bool {
    matches!(
        b.get(..4),
        Some([0, 1, 0, 0]) | Some(b"OTTO") | Some(b"true") | Some(b"ttcf")
    )
}

/// Decode a `.fntdata` part to plain font bytes.
pub fn decode_fntdata(raw: &[u8]) -> FontData {
    if is_sfnt(raw) {
        return FontData::Font(raw.to_vec());
    }
    // EOT header: EOTSize, FontDataSize, Version, Flags; the font data is the last FontDataSize bytes.
    let (Some(eot), Some(size), Some(_version), Some(flags)) =
        (le32(raw, 0), le32(raw, 4), le32(raw, 8), le32(raw, 12))
    else {
        return FontData::Invalid;
    };
    // the magic number 0x504C sits at offset 34 in every EOT header
    if raw.get(34..36) != Some(&[0x4c, 0x50]) {
        return FontData::Invalid;
    }
    if flags & 0x4 != 0 {
        return FontData::Compressed;
    }
    let (eot, size) = (eot as usize, size as usize);
    if eot > raw.len() || size == 0 || size > eot {
        return FontData::Invalid;
    }
    let mut data = raw[eot - size..eot].to_vec();
    if flags & 0x1000_0000 != 0 {
        for b in &mut data {
            *b ^= 0x50;
        }
    }
    if is_sfnt(&data) {
        FontData::Font(data)
    } else {
        FontData::Invalid
    }
}

/// Wrap plain font bytes in a minimal EOT (for tests and tools).
pub fn wrap_eot(font: &[u8], xor: bool) -> Vec<u8> {
    let header = 82usize; // fixed fields plus empty name strings
    let total = header + font.len();
    let mut v = vec![0u8; header];
    v[0..4].copy_from_slice(&(total as u32).to_le_bytes());
    v[4..8].copy_from_slice(&(font.len() as u32).to_le_bytes());
    v[8..12].copy_from_slice(&0x0002_0001u32.to_le_bytes());
    let flags: u32 = if xor { 0x1000_0000 } else { 0 };
    v[12..16].copy_from_slice(&flags.to_le_bytes());
    v[34] = 0x4c;
    v[35] = 0x50;
    v.extend(font.iter().map(|b| if xor { b ^ 0x50 } else { *b }));
    v
}
