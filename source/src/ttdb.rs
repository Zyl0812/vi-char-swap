//! The game's own picture file, `data\ttdb\ui\ttdb_ui.ttpf`: finds the textures asked for by
//! their 64-bit keys and turns them into pixels. Only what the portraits need: 128 x 128, BC7, one
//! piece of plain zlib data each. Anything else is refused with a reason.
//!
//! The file, as read on version 1.0.2.1 (2026-12-20; all numbers little-endian):
//! - `RDS5`, then the number of pieces; from 0x18 on, 8 bytes a piece: {w1, w2}. The piece is at
//!   (w1 & 0xffffff) * 256 in the file; bit 26 of w1 set: packed another way (not read here). Its
//!   first page (4 KiB, counted from 1) is (w2 & 0xfffff) * 4 + (w1 >> 30).
//! - Soon after that table `ETPF`, at +8 the number of textures, from +16 a record of 16 bytes
//!   each, then their keys, 8 bytes each. A record: width - 1 in bits 0-13 of its first word,
//!   height - 1 in bits 14-27, its top four bits 1 for tiles of 4 KiB; the format (DXGI's numbers)
//!   in bits 3-9 of the second word; the first page in bits 0-19 of the third.
//! - A tile of 4 KiB holds 16 x 16 blocks, the place of one made of the bits of its column x and
//!   row y in the order y0 y1 x0 x1 y2 x2 y3 x3, lowest first.
//!
//! The inflating is done by miniz_oxide (see THIRD-PARTY-LICENSES.txt).
//!
//! Nothing here may panic (the release build ends the whole game on one): every place and size
//! comes from the file and is checked before it is used, and no buffer is larger than the limits
//! below.

use std::io::{ErrorKind, Read, Seek, SeekFrom};

/// The side of a portrait, in pixels.
pub const SIDE: usize = 128;
/// A portrait's blocks: 32 x 32 of 16 bytes, four tiles.
const PACKED: usize = SIDE * SIDE;
/// The most that is read of a portrait's zlib data: even data that does not shrink is only a few
/// bytes longer than it was.
const MOST_INPUT: usize = PACKED + 1024;
/// The most pieces or textures the file may say it has (the real one: 11,912 and 10,013).
const MOST_ENTRIES: usize = 100_000;

/// Why there is no picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bad {
    /// The file could not be read that far.
    Read,
    /// It is not a picture file of the kind known.
    Kind,
    /// The key is not in it.
    Missing,
    /// The texture is of another size, format or packing.
    Shape,
    /// Its data is broken.
    Damaged,
    Memory,
}

impl Bad {
    pub fn why(self) -> &'static str {
        match self {
            Bad::Read => "could not be read from the game's file",
            Bad::Kind => "not a picture file of the kind known",
            Bad::Missing => "not in the game's file",
            Bad::Shape => "of another size or format in the game's file",
            Bad::Damaged => "damaged in the game's file",
            Bad::Memory => "not enough memory",
        }
    }
}

/// `size` times `value`, or none if there is no memory for it (a plain `vec!` would end the game).
pub fn buffer<T: Copy>(size: usize, value: T) -> Option<Vec<T>> {
    let mut v = Vec::new();
    v.try_reserve_exact(size).ok()?;
    v.resize(size, value);
    Some(v)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// Up to `most` bytes from `at` on; fewer only at the file's end.
fn read_at<R: Read + Seek>(file: &mut R, at: u64, most: usize) -> Result<Vec<u8>, Bad> {
    let mut out = buffer(most, 0u8).ok_or(Bad::Memory)?;
    file.seek(SeekFrom::Start(at)).map_err(|_| Bad::Read)?;
    let mut have = 0;
    while let Some(room) = out.get_mut(have..).filter(|r| !r.is_empty()) {
        match file.read(room) {
            Ok(0) => break,
            Ok(n) => have += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Err(Bad::Read),
        }
    }
    out.truncate(have);
    Ok(out)
}

fn read_all<R: Read + Seek>(file: &mut R, at: u64, size: usize) -> Result<Vec<u8>, Bad> {
    let b = read_at(file, at, size)?;
    if b.len() == size { Ok(b) } else { Err(Bad::Read) }
}

/// The packed data of each texture asked for, in the order of `keys`. This only reads, so that
/// the file can be closed again at once: the work is `unpack`'s.
pub fn read<R: Read + Seek>(file: &mut R, keys: &[u64]) -> Result<Vec<Result<Vec<u8>, Bad>>, Bad> {
    let start = read_all(file, 0, 0x18)?;
    if start.get(..4) != Some(b"RDS5") {
        return Err(Bad::Kind);
    }
    let pieces = u32_at(&start, 4).map_or(0, |n| n as usize);
    if pieces == 0 || pieces > MOST_ENTRIES {
        return Err(Bad::Kind);
    }
    let table = read_all(file, 0x18, pieces * 8)?;
    // The list of textures begins at the next round place: looked for, not counted on.
    let after = 0x18 + pieces as u64 * 8;
    let near = read_at(file, after, 4096)?;
    let list = near.windows(4).position(|w| w == b"ETPF").ok_or(Bad::Kind)?;
    let textures = u32_at(&near, list + 8).map_or(0, |n| n as usize);
    if textures == 0 || textures > MOST_ENTRIES {
        return Err(Bad::Kind);
    }
    let records_at = after + list as u64 + 16;
    let records = read_all(file, records_at, textures * 16)?;
    let names = read_all(file, records_at + textures as u64 * 16, textures * 8)?;

    let mut out = Vec::new();
    out.try_reserve_exact(keys.len()).map_err(|_| Bad::Memory)?;
    out.extend(keys.iter().map(|key| one(file, &table, &records, &names, *key)));
    Ok(out)
}

fn one<R: Read + Seek>(file: &mut R, table: &[u8], records: &[u8], names: &[u8], key: u64) -> Result<Vec<u8>, Bad> {
    let n = names.chunks_exact(8).position(|k| k == key.to_le_bytes()).ok_or(Bad::Missing)?;
    let word = |i: usize| u32_at(records, n * 16 + i * 4).ok_or(Bad::Kind);
    let (size, kind, page) = (word(0)?, word(1)?, word(2)? & 0xF_FFFF);
    let (width, height) = ((size & 0x3FFF) as usize + 1, (size >> 14 & 0x3FFF) as usize + 1);
    // 98 is BC7, 99 the same with its colours marked as sRGB.
    if (width, height, size >> 28) != (SIDE, SIDE, 1) || !matches!(kind >> 3 & 0x7F, 98 | 99) {
        return Err(Bad::Shape);
    }
    let w1 = table
        .chunks_exact(8)
        .filter_map(|p| Some((u32_at(p, 0)?, u32_at(p, 4)?)))
        .find(|(w1, w2)| (w2 & 0xF_FFFF) * 4 + (w1 >> 30) == page)
        .ok_or(Bad::Shape)?
        .0;
    if w1 & 1 << 26 != 0 {
        return Err(Bad::Shape);
    }
    let data = read_at(file, u64::from(w1 & 0xFF_FFFF) * 256, MOST_INPUT)?;
    if data.is_empty() { Err(Bad::Read) } else { Ok(data) }
}

/// The place of a block in a tile of 4 KiB, from its column and row there (0 to 15).
fn place(x: usize, y: usize) -> usize {
    let bit = |v: usize, from: usize, to: usize| (v >> from & 1) << to;
    bit(y, 0, 0) | bit(y, 1, 1) | bit(x, 0, 2) | bit(x, 1, 3) | bit(y, 2, 4) | bit(x, 2, 5) | bit(y, 3, 6) | bit(x, 3, 7)
}

/// The room `unpack` works in, taken once for all pictures.
pub struct Room {
    blocks: Vec<u8>,
    pixels: Vec<[u8; 4]>,
}

impl Room {
    pub fn new() -> Option<Room> {
        Some(Room { blocks: buffer(PACKED, 0)?, pixels: buffer(SIDE * SIDE, [0; 4])? })
    }
}

/// A portrait's pixels from what `read` gave: row by row, red, green, blue, alpha (alpha not
/// multiplied in). Takes no memory of its own (see `pics::quietly`).
pub fn unpack<'a>(data: &[u8], room: &'a mut Room) -> Result<&'a [[u8; 4]], Bad> {
    let Room { blocks, pixels: out } = room;
    match miniz_oxide::inflate::decompress_slice_iter_to_slice(blocks, std::iter::once(data), true, false) {
        Ok(n) if n == PACKED => {}
        _ => return Err(Bad::Damaged),
    }
    for by in 0..SIDE / 4 {
        for bx in 0..SIDE / 4 {
            let tile = by / 16 * (SIDE / 64) + bx / 16;
            let at = tile * 4096 + place(bx % 16, by % 16) * 16;
            let Some(b) = blocks.get(at..at + 16).and_then(|b| b.try_into().ok()) else { return Err(Bad::Damaged) };
            for (i, pixel) in crate::bc7::block(b).into_iter().enumerate() {
                if let Some(o) = out.get_mut((by * 4 + i / 4) * SIDE + bx * 4 + i % 4) {
                    *o = pixel;
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Cursor;

    fn unpack(data: &[u8]) -> Result<Vec<[u8; 4]>, Bad> {
        super::unpack(data, &mut Room::new().unwrap()).map(<[_]>::to_vec)
    }

    /// A block of one colour (mode 5: seven bits a colour, eight of alpha).
    fn plain(r: u8, g: u8, b: u8, a: u8) -> [u8; 16] {
        let (mut v, mut at) = (1u128 << 5, 8);
        for (c, n) in [(r >> 1, 7), (g >> 1, 7), (b >> 1, 7), (a, 8)] {
            v |= (u128::from(c) | u128::from(c) << n) << at;
            at += 2 * n;
        }
        v.to_le_bytes()
    }

    /// Made-up blocks in the file's order: red grows with the column, green with the row.
    fn made_up() -> Vec<u8> {
        let mut out = vec![0; PACKED];
        for y in 0..32 {
            for x in 0..32 {
                let at = (y / 16 * 2 + x / 16) * 4096 + place(x % 16, y % 16) * 16;
                out[at..at + 16].copy_from_slice(&plain(x as u8 * 8, y as u8 * 8, 64, 255));
            }
        }
        out
    }

    pub fn packed() -> Vec<u8> {
        miniz_oxide::deflate::compress_to_vec_zlib(&made_up(), 6)
    }

    /// A small file of the game's kind with the textures given: (key, width - 1, format, packed
    /// the other way, data).
    pub fn file(textures: &[(u64, u32, u32, bool, Vec<u8>)]) -> Vec<u8> {
        let n = textures.len();
        let list = (0x18 + n * 8).next_multiple_of(256);
        let mut f = vec![0u8; (list + 16 + n * 24).next_multiple_of(256)];
        let put = |f: &mut Vec<u8>, at: usize, v: &[u8]| f[at..at + v.len()].copy_from_slice(v);
        put(&mut f, 0, b"RDS5");
        put(&mut f, 4, &(n as u32).to_le_bytes());
        put(&mut f, list, b"ETPF");
        put(&mut f, list + 8, &(n as u32).to_le_bytes());
        for (i, (key, wide, format, other, data)) in textures.iter().enumerate() {
            let page = 1 + i as u32 * 5;
            let w1 = (f.len() / 256) as u32 | u32::from(*other) << 26 | (page % 4) << 30;
            put(&mut f, 0x18 + i * 8, &w1.to_le_bytes());
            put(&mut f, 0x1C + i * 8, &(page / 4).to_le_bytes());
            let record = list + 16 + i * 16;
            put(&mut f, record, &(wide | 127 << 14 | 1 << 28).to_le_bytes());
            put(&mut f, record + 4, &(format << 3).to_le_bytes());
            put(&mut f, record + 8, &page.to_le_bytes());
            put(&mut f, list + 16 + n * 16 + i * 8, &key.to_le_bytes());
            f.extend(data);
            f.resize(f.len().next_multiple_of(256), 0);
        }
        f
    }

    #[test]
    fn a_made_up_file_gives_its_picture() {
        let f = file(&[(7, 127, 98, false, vec![1, 2, 3]), (9, 127, 98, false, packed())]);
        let got = read(&mut Cursor::new(&f), &[9, 7, 8]).unwrap();
        assert_eq!(got[2], Err(Bad::Missing));
        assert_eq!(unpack(got[1].as_ref().unwrap()), Err(Bad::Damaged));
        let p = unpack(got[0].as_ref().unwrap()).unwrap();
        // Seven bits a colour: the lowest bit is the highest one again.
        let seven = |v: usize| v as u8 & 0xFE | v as u8 >> 7;
        for (i, p) in p.iter().enumerate() {
            let (x, y) = (i % SIDE, i / SIDE);
            assert_eq!(*p, [seven(x / 4 * 8), seven(y / 4 * 8), 64, 255], "pixel {x}, {y}");
        }
    }

    #[test]
    fn other_shapes_are_refused() {
        let f = file(&[(1, 255, 98, false, packed()), (2, 127, 71, false, packed()), (3, 127, 98, true, packed())]);
        assert!(read(&mut Cursor::new(&f), &[1, 2, 3]).unwrap().iter().all(|r| *r == Err(Bad::Shape)));
    }

    #[test]
    fn data_of_the_wrong_length_is_refused() {
        for n in [0, 16, PACKED - 16, PACKED + 16, PACKED * 8] {
            assert_eq!(unpack(&miniz_oxide::deflate::compress_to_vec_zlib(&vec![0; n], 6)), Err(Bad::Damaged), "{n}");
        }
        assert_eq!(unpack(&[]), Err(Bad::Damaged));
    }

    #[test]
    fn a_file_cut_short_anywhere_is_survived() {
        let f = file(&[(9, 127, 98, false, packed())]);
        for end in 0..f.len() {
            if let Ok(got) = read(&mut Cursor::new(&f[..end]), &[9]) {
                let _ = got[0].as_ref().map(|d| unpack(d));
            }
        }
    }

    #[test]
    fn a_file_with_bytes_changed_is_survived() {
        let good = file(&[(9, 127, 98, false, packed()), (10, 127, 98, false, packed())]);
        let mut x = 88_172_645_463_325_252u64;
        for _ in 0..5_000 {
            let mut f = good.clone();
            for _ in 0..3 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                // Half of the changes in the tables, half anywhere.
                let among = if x & 1 == 0 { 0x260 } else { f.len() };
                f[(x >> 8) as usize % among] = (x >> 56) as u8;
            }
            if let Ok(got) = read(&mut Cursor::new(&f), &[9, 10]) {
                got.into_iter().flatten().for_each(|d| drop(unpack(&d)));
            }
        }
    }

    #[test]
    fn a_count_too_large_is_refused_before_memory_is_asked_for() {
        let mut f = file(&[(9, 127, 98, false, packed())]);
        f[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(read(&mut Cursor::new(&f), &[9]).unwrap_err(), Bad::Kind);
    }
}
