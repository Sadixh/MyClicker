//! Minimal PNG and ICO writers.

/// CRC-32 (IEEE), as used by PNG.
pub fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *slot = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ u32::from(b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = Vec::with_capacity(4 + data.len());
    body.extend_from_slice(kind);
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

/// Encodes straight-alpha RGBA8 pixels as a PNG.
pub fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width as usize * 4 + 1) * height as usize);
    for row in rgba.chunks(width as usize * 4) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 10);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &compressed);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// One image of an icon.
pub struct IconImage {
    pub size: u32,
    pub png: Vec<u8>,
}

/// Builds a .ico file with PNG-compressed entries (supported since Vista).
pub fn ico(images: &[IconImage]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for img in images {
        let dim = if img.size >= 256 { 0 } else { img.size as u8 };
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(img.png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += img.png.len() as u32;
    }
    for img in images {
        out.extend_from_slice(&img.png);
    }
    out
}

/// Parses a .ico produced by [`ico`] back into (size, data) entries.
pub fn parse_ico(data: &[u8]) -> Option<Vec<(u32, Vec<u8>)>> {
    let rd16 = |o: usize| data.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let rd32 = |o: usize| data.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if rd16(0)? != 0 || rd16(2)? != 1 {
        return None;
    }
    let n = usize::from(rd16(4)?);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let e = 6 + 16 * i;
        let dim = u32::from(*data.get(e)?);
        let size = if dim == 0 { 256 } else { dim };
        let len = rd32(e + 8)? as usize;
        let off = rd32(e + 12)? as usize;
        out.push((size, data.get(off..off + len)?.to_vec()));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_reference() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn ico_round_trip() {
        let a = IconImage { size: 16, png: png(16, 16, &[255u8; 16 * 16 * 4]) };
        let b = IconImage { size: 256, png: vec![1, 2, 3] };
        let file = ico(&[a, b]);
        let parsed = parse_ico(&file).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, 16);
        assert_eq!(parsed[1], (256, vec![1, 2, 3]));
        assert!(parsed[0].1.starts_with(b"\x89PNG"));
    }
}
