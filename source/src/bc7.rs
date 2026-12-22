//! BC7 blocks to pixels, for the portraits in the game's own picture file (`ttdb`). Written from
//! the format's public description (the Khronos Data Format Specification, "BPTC"); the tables
//! are that format's constants. Every block of 16 bytes gives 16 pixels, whatever is in it: a
//! block of no known mode is clear black, as the format says.
//!
//! Nothing here can read or write outside its arrays: every index is cut to the array's size
//! (the release build ends the whole game on a panic).

/// Which of two sets of colours each of the 16 pixels uses, one bit a pixel, by partition.
#[rustfmt::skip]
const TWO: [u16; 64] = [
    0xCCCC, 0x8888, 0xEEEE, 0xECC8, 0xC880, 0xFEEC, 0xFEC8, 0xEC80, 0xC800, 0xFFEC, 0xFE80, 0xE800, 0xFFE8, 0xFF00, 0xFFF0, 0xF000,
    0xF710, 0x008E, 0x7100, 0x08CE, 0x008C, 0x7310, 0x3100, 0x8CCE, 0x088C, 0x3110, 0x6666, 0x366C, 0x17E8, 0x0FF0, 0x718E, 0x399C,
    0xAAAA, 0xF0F0, 0x5A5A, 0x33CC, 0x3C3C, 0x55AA, 0x9696, 0xA55A, 0x73CE, 0x13C8, 0x324C, 0x3BDC, 0x6996, 0xC33C, 0x9966, 0x0660,
    0x0272, 0x04E4, 0x4E40, 0x2720, 0xC936, 0x936C, 0x39C6, 0x639C, 0x9336, 0x9CC6, 0x817E, 0xE718, 0xCCF0, 0x0FCC, 0x7744, 0xEE22,
];
/// The same for three sets: a digit a pixel.
#[rustfmt::skip]
const THREE: [&[u8; 16]; 64] = [
    b"0011001102212222", b"0001001122112221", b"0000200122112211", b"0222002200110111", b"0000000011221122", b"0011001100220022", b"0022002211111111", b"0011001122112211",
    b"0000000011112222", b"0000111111112222", b"0000111122222222", b"0012001200120012", b"0112011201120112", b"0122012201220122", b"0011011211221222", b"0011200122002220",
    b"0001001101121122", b"0111001120012200", b"0000112211221122", b"0022002200221111", b"0111011102220222", b"0001000122212221", b"0000001101220122", b"0000110022102210",
    b"0122012200110000", b"0012001211222222", b"0110122112210110", b"0000011012211221", b"0022110211020022", b"0110011020022222", b"0011012201220011", b"0000200022112221",
    b"0000000211221222", b"0222002200120011", b"0011001200220222", b"0120012001200120", b"0000111122220000", b"0120120120120120", b"0120201212010120", b"0011220011220011",
    b"0011112222000011", b"0101010122222222", b"0000000021212121", b"0022112200221122", b"0022001100220011", b"0220122102201221", b"0101222222220101", b"0000212121212121",
    b"0101010101012222", b"0222011102220111", b"0002111200021112", b"0000211221122112", b"0222011101110222", b"0002111211120002", b"0110011001102222", b"0000000021122112",
    b"0110011022222222", b"0022001100110022", b"0022112211220022", b"0000000000002112", b"0002000100020001", b"0222122202221222", b"0101222222222222", b"0111201122012220",
];
/// The pixel of each later set whose number is stored one bit shorter: of two sets, then of three.
#[rustfmt::skip]
const ANCHOR_TWO: [u8; 64] = [
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 2, 8, 2, 2, 8, 8, 15, 2, 8, 2, 2, 8, 8, 2, 2,
    15, 15, 6, 8, 2, 8, 15, 15, 2, 8, 2, 2, 2, 15, 15, 6, 6, 2, 6, 8, 15, 15, 2, 2, 15, 15, 15, 15, 15, 2, 2, 15,
];
#[rustfmt::skip]
const ANCHOR_THREE: [[u8; 64]; 2] = [
    [
        3, 3, 15, 15, 8, 3, 15, 15, 8, 8, 6, 6, 6, 5, 3, 3, 3, 3, 8, 15, 3, 3, 6, 10, 5, 8, 8, 6, 8, 5, 15, 15,
        8, 15, 3, 5, 6, 10, 8, 15, 15, 3, 15, 5, 15, 15, 15, 15, 3, 15, 5, 5, 5, 8, 5, 10, 5, 10, 8, 13, 15, 12, 3, 3,
    ],
    [
        15, 8, 8, 3, 15, 15, 3, 8, 15, 15, 15, 15, 15, 15, 15, 8, 15, 8, 15, 3, 15, 8, 15, 8, 3, 15, 6, 10, 15, 15, 10, 8,
        15, 3, 15, 10, 10, 8, 9, 10, 6, 15, 8, 15, 3, 6, 6, 8, 15, 3, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 3, 15, 15, 8,
    ],
];

/// The low bits of the end colours: none, one for each, or (mode 1) one for each pair of ends.
#[derive(Clone, Copy, PartialEq)]
enum Low {
    None,
    Each,
    Pair,
}

/// How a mode lays out its 128 bits: how many sets of colours, then widths in bits.
struct Mode {
    sets: usize,
    partition: u32,
    rotation: u32,
    swap: u32,
    colour: u32,
    alpha: u32,
    low: Low,
    index: u32,
    index2: u32,
}

#[rustfmt::skip]
const MODES: [Mode; 8] = [
    Mode { sets: 3, partition: 4, rotation: 0, swap: 0, colour: 4, alpha: 0, low: Low::Each, index: 3, index2: 0 },
    Mode { sets: 2, partition: 6, rotation: 0, swap: 0, colour: 6, alpha: 0, low: Low::Pair, index: 3, index2: 0 },
    Mode { sets: 3, partition: 6, rotation: 0, swap: 0, colour: 5, alpha: 0, low: Low::None, index: 2, index2: 0 },
    Mode { sets: 2, partition: 6, rotation: 0, swap: 0, colour: 7, alpha: 0, low: Low::Each, index: 2, index2: 0 },
    Mode { sets: 1, partition: 0, rotation: 2, swap: 1, colour: 5, alpha: 6, low: Low::None, index: 2, index2: 3 },
    Mode { sets: 1, partition: 0, rotation: 2, swap: 0, colour: 7, alpha: 8, low: Low::None, index: 2, index2: 2 },
    Mode { sets: 1, partition: 0, rotation: 0, swap: 0, colour: 7, alpha: 7, low: Low::Each, index: 4, index2: 0 },
    Mode { sets: 2, partition: 6, rotation: 0, swap: 0, colour: 5, alpha: 5, low: Low::Each, index: 2, index2: 0 },
];

/// The share of the second end colour, of 64, for an index of 2, 3 or 4 bits.
fn weight(bits: u32, index: u32) -> u32 {
    const W2: [u32; 4] = [0, 21, 43, 64];
    const W3: [u32; 8] = [0, 9, 18, 27, 37, 46, 55, 64];
    const W4: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];
    let i = index as usize;
    match bits {
        2 => W2[i & 3],
        3 => W3[i & 7],
        _ => W4[i & 15],
    }
}

/// The block's bits, taken from the lowest up. Past the end there are only zeros.
struct Bits(u128);

impl Bits {
    /// The next `n` bits (8 at most).
    fn take(&mut self, n: u32) -> u32 {
        let n = n.min(8);
        let v = self.0 as u32 & ((1 << n) - 1);
        self.0 >>= n;
        v
    }
}

/// A colour of `bits` bits (5 to 8) spread over the 0 to 255 of a byte.
fn widen(v: u32, bits: u32) -> u32 {
    let bits = bits.clamp(5, 8);
    let v = v << (8 - bits);
    (v | v >> bits) & 0xFF
}

/// One block: its 16 pixels, row by row, as red, green, blue, alpha (alpha not multiplied in).
pub fn block(bytes: &[u8; 16]) -> [[u8; 4]; 16] {
    let mut out = [[0u8; 4]; 16];
    let all = u128::from_le_bytes(*bytes);
    let number = all.trailing_zeros();
    let Some(m) = MODES.get(number as usize) else { return out };
    let mut bits = Bits(all >> (number + 1));
    let partition = bits.take(m.partition) as usize & 63;
    let rotation = bits.take(m.rotation) as usize;
    let swapped = bits.take(m.swap) == 1;

    // The end colours: all the reds, then the greens, the blues and the alphas; then the low bits.
    let ends = m.sets * 2;
    let width = |channel: usize| if channel < 3 { m.colour } else { m.alpha };
    let mut end = [[0u32; 4]; 6];
    for channel in 0..4 {
        for e in end.iter_mut().take(ends) {
            e[channel] = bits.take(width(channel));
        }
    }
    let mut low = [0u32; 6];
    match m.low {
        Low::None => {}
        Low::Each => low.iter_mut().take(ends).for_each(|l| *l = bits.take(1)),
        Low::Pair => low.chunks_mut(2).take(m.sets).for_each(|pair| {
            let l = bits.take(1);
            pair.fill(l);
        }),
    }
    for (e, l) in end.iter_mut().zip(low) {
        for (channel, v) in e.iter_mut().enumerate() {
            *v = match (width(channel), m.low) {
                (0, _) => 255,
                (n, Low::None) => widen(*v, n),
                (n, _) => widen(*v << 1 | l, n + 1),
            };
        }
    }

    // Which set each pixel is of, and its place between that set's two ends.
    let set_of = |pixel: usize| match m.sets {
        1 => 0,
        2 => usize::from(TWO[partition] >> pixel & 1),
        _ => usize::from(THREE[partition][pixel] & 3).min(2),
    };
    let anchor = |pixel: usize| match set_of(pixel) {
        0 => pixel == 0,
        _ if m.sets == 2 => pixel == usize::from(ANCHOR_TWO[partition]),
        s => pixel == usize::from(ANCHOR_THREE[(s - 1) & 1][partition]),
    };
    let mut first = [0u32; 16];
    for (pixel, i) in first.iter_mut().enumerate() {
        *i = bits.take(m.index - u32::from(anchor(pixel)));
    }
    let (mut second, mut index2) = (first, m.index);
    if m.index2 != 0 {
        index2 = m.index2;
        for (pixel, i) in second.iter_mut().enumerate() {
            *i = bits.take(index2 - u32::from(pixel == 0));
        }
    }
    let ((colour, colour_bits), (alpha, alpha_bits)) =
        if swapped { ((second, index2), (first, m.index)) } else { ((first, m.index), (second, index2)) };

    for (pixel, o) in out.iter_mut().enumerate() {
        let set = set_of(pixel) * 2;
        let (a, b) = (end[set], end[set + 1]);
        let (c, t) = (weight(colour_bits, colour[pixel]), weight(alpha_bits, alpha[pixel]));
        for channel in 0..4 {
            let w = if channel < 3 { c } else { t };
            o[channel] = (((64 - w) * a[channel] + w * b[channel] + 32) >> 6) as u8;
        }
        if rotation != 0 {
            o.swap(3, (rotation - 1) & 3);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Puts values into a block, lowest bits first.
    struct Put(u128, u32);
    impl Put {
        fn new(mode: u32) -> Put {
            Put(1 << mode, mode + 1)
        }
        fn add(mut self, v: u128, n: u32) -> Put {
            assert!(v < 1 << n);
            self.0 |= v << self.1;
            self.1 += n;
            self
        }
        fn done(self) -> [u8; 16] {
            assert_eq!(self.1, 128);
            self.0.to_le_bytes()
        }
    }

    #[test]
    fn mode_6_goes_from_one_end_to_the_other() {
        // Red 255 to 0, green 1 to 254, blue 1 to 0, alpha 255 to 0: seven bits each, then the
        // low bit of either end, then 16 places of four bits (the first of three).
        let ends = [(127, 0), (0, 127), (0, 0), (127, 0)];
        let mut b = ends.iter().fold(Put::new(6), |b, e| b.add(e.0, 7).add(e.1, 7)).add(1, 1).add(0, 1).add(0, 3);
        for i in 1..16 {
            b = b.add(i, 4);
        }
        let p = block(&b.done());
        assert_eq!(p[0], [255, 1, 1, 255]);
        assert_eq!(p[15], [0, 254, 0, 0]);
        assert!(p.windows(2).all(|w| w[0][0] > w[1][0] && w[0][3] > w[1][3] && w[0][1] < w[1][1]));
    }

    #[test]
    fn mode_5_turns_alpha_into_a_colour() {
        // Rotation 1: red and alpha change places.
        let b = [(10, 7), (20, 7), (30, 7), (200, 8)].iter().fold(Put::new(5).add(1, 2), |b, (v, n)| b.add(*v, *n).add(*v, *n));
        let b = b.add(0, 31).add(0, 31).done();
        assert!(block(&b).iter().all(|p| *p == [200, 40, 60, 20]));
    }

    #[test]
    fn a_block_of_no_mode_is_clear() {
        assert_eq!(block(&[0; 16]), [[0; 4]; 16]);
    }

    #[test]
    fn any_bits_give_pixels() {
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            u128::from(x)
        };
        for n in 0..40_000 {
            // Every mode in turn: its bit set, and none below it.
            let v = (next() << 64 | next()) & !0xFF | (next() & 0xFE | 1) << (n % 8) & 0xFF;
            block(&v.to_le_bytes());
        }
    }

    /// For a comparison with another decoder: the blocks of the file `PSWAP_BC7_BLOCKS` (16
    /// bytes each), decoded one after another into `PSWAP_BC7_OUT` (64 bytes each).
    #[test]
    #[ignore = "needs PSWAP_BC7_BLOCKS and PSWAP_BC7_OUT"]
    fn blocks_of_a_file() {
        let data = std::fs::read(std::env::var("PSWAP_BC7_BLOCKS").unwrap()).unwrap();
        let out: Vec<u8> = data.chunks_exact(16).flat_map(|b| block(b.try_into().unwrap())).flatten().collect();
        std::fs::write(std::env::var("PSWAP_BC7_OUT").unwrap(), out).unwrap();
    }
}
