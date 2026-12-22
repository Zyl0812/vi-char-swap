//! For the tests only: pixels to a PNG file, so that the menu can be looked at without the game.

/// A square or any other picture of `width` pixels a row (red, green, blue, alpha) as a PNG.
pub fn png(px: &[[u8; 4]], width: usize) -> Vec<u8> {
    let mut rows = Vec::new();
    for row in px.chunks(width) {
        rows.push(0);
        rows.extend(row.iter().flatten());
    }
    let mut out = b"\x89PNG\r\n\x1A\n".to_vec();
    let mut part = |kind: &[u8; 4], data: &[u8]| {
        let body = [kind, data].concat();
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    };
    let size = [(width as u32).to_be_bytes(), ((px.len() / width) as u32).to_be_bytes()].concat();
    part(b"IHDR", &[&size[..], &[8, 6, 0, 0, 0]].concat());
    part(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&rows, 6));
    part(b"IEND", &[]);
    out
}

fn crc(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |c, b| (0..8).fold(c ^ u32::from(*b), |c, _| c >> 1 ^ if c & 1 == 1 { 0xEDB8_8320 } else { 0 }))
}
