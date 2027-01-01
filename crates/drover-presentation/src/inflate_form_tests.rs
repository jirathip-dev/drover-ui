use super::inflate::inflate;

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
#[path = "inflate_props.rs"]
mod props;

const END: usize = 256;
const LENGTHS: [(usize, u32); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
const DISTANCES: [usize; 32] = [5; 32];

#[derive(Default)]
struct Packer {
    bytes: Vec<u8>,
    used: u32,
}

impl Packer {
    fn bits(&mut self, value: usize, count: u32) {
        for at in 0..count {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if value >> at & 1 == 1 {
                *self.bytes.last_mut().unwrap() |= 1 << (self.used % 8);
            }
            self.used += 1;
        }
    }

    fn symbol(&mut self, lengths: &[usize], symbol: usize) {
        let own = lengths[symbol];
        let with = |bits: usize| lengths.iter().filter(|length| **length == bits).count();
        let first = (1..own).fold(0, |code, bits| (code + with(bits)) << 1);
        let before = lengths[..symbol].iter().filter(|length| **length == own).count();
        let code = first + before;
        (0..own).rev().for_each(|at| self.bits(code >> at & 1, 1));
    }

    fn stored(&mut self, last: bool, data: &[u8]) {
        self.bits(usize::from(last), 3);
        self.used = self.used.next_multiple_of(8);
        let size = u16::try_from(data.len()).unwrap();
        let sizes = [size.to_le_bytes(), (!size).to_le_bytes()].concat();
        self.bytes.extend([&sizes, data].concat());
        self.used = u32::try_from(self.bytes.len() * 8).unwrap();
    }

    fn header(&mut self, literals: usize, distances: usize, codes: &[usize; 19]) {
        self.bits(0b101, 3);
        self.bits(literals - 257, 5);
        self.bits(distances - 1, 5);
        self.bits(15, 4);
        for place in ORDER {
            self.bits(codes[place], 3);
        }
    }
}

fn fixed() -> Vec<usize> {
    (0..288)
        .map(|symbol| match symbol {
            144..256 => 9,
            256..280 => 7,
            _ => 8,
        })
        .collect()
}

fn pattern(size: usize) -> Vec<u8> {
    (0..251).cycle().take(size).collect()
}

fn far(symbol: usize) -> (usize, u32) {
    let extra = u32::try_from(symbol / 2).unwrap().saturating_sub(1);
    let base = if symbol < 2 { symbol } else { (2 + symbol % 2) << extra };
    (base + 1, extra)
}

#[test]
fn every_length_and_distance_copies_the_bytes_it_names() {
    let mut out = pattern(32_768);
    let mut pack = Packer::default();
    pack.stored(false, &out);
    pack.bits(0b011, 3);
    for symbol in 0..30 {
        let near = symbol.min(28);
        let ((length, more), (distance, further)) = (LENGTHS[near], far(symbol));
        for most in [0, usize::MAX] {
            let (longer, back) = (most & ((1 << more) - 1), most & ((1 << further) - 1));
            pack.symbol(&fixed(), 257 + near);
            pack.bits(longer, more);
            pack.symbol(&DISTANCES, symbol);
            pack.bits(back, further);
            let start = out.len() - distance - back;
            (start..start + length + longer).for_each(|at| out.push(out[at]));
        }
    }
    pack.symbol(&fixed(), END);
    assert_eq!(inflate(&pack.bytes, out.len()), Some(out.clone()));
    assert_eq!(inflate(&pack.bytes, out.len() - 1), None);
}

#[test]
fn a_length_or_distance_the_format_leaves_out_is_refused() {
    let data = pattern(40_000);
    for (length, distance) in [(286, 0), (287, 0), (257, 30), (257, 31)] {
        let mut pack = Packer::default();
        pack.stored(false, &data);
        pack.bits(0b011, 3);
        pack.symbol(&fixed(), length);
        pack.symbol(&DISTANCES, distance);
        pack.bits(0, 14);
        pack.symbol(&fixed(), END);
        assert_eq!(inflate(&pack.bytes, 50_000), None, "{length} {distance}");
    }
    let mut early = Packer::default();
    early.bits(0b011, 3);
    early.symbol(&fixed(), 65);
    early.symbol(&fixed(), 257);
    early.symbol(&DISTANCES, 1);
    early.symbol(&fixed(), END);
    assert_eq!(inflate(&early.bytes, 10), None, "a copy from before the start");
}

#[test]
fn codes_may_be_fifteen_bits_long() {
    let mut codes = [4; 19];
    codes[16..].fill(0);
    let mut literals = [0; 257];
    (0..15).for_each(|symbol| literals[symbol] = symbol + 1);
    literals[END] = 15;
    let mut pack = Packer::default();
    pack.header(257, 1, &codes);
    for length in literals.iter().chain(&[1]) {
        pack.symbol(&codes, *length);
    }
    (0..15).chain([END]).for_each(|symbol| pack.symbol(&literals, symbol));
    assert_eq!(inflate(&pack.bytes, 15), Some((0..15).collect()));
}

fn repeated(distances: &[(usize, usize, u32)]) -> Vec<u8> {
    let mut codes = [4; 19];
    codes[..6].fill(5);
    let runs = [
        (18, 127, 7),
        (17, 7, 3),
        (5, 0, 0),
        (16, 3, 2),
        (16, 0, 2),
        (18, 0, 7),
        (17, 0, 3),
        (5, 0, 0),
        (16, 3, 2),
        (16, 3, 2),
        (16, 3, 2),
        (18, 54, 7),
        (5, 0, 0),
        (5, 0, 0),
        (5, 0, 0),
    ];
    let mut literals = [0; 259];
    for range in [148..158, 172..191, 256..259] {
        literals[range].fill(5);
    }
    let mut pack = Packer::default();
    pack.header(259, 2, &codes);
    for (symbol, extra, bits) in runs.iter().chain(distances) {
        pack.symbol(&codes, *symbol);
        pack.bits(*extra, *bits);
    }
    for symbol in [148, 190, 257] {
        pack.symbol(&literals, symbol);
    }
    pack.symbol(&[1, 1], 1);
    pack.symbol(&literals, END);
    pack.bytes
}

#[test]
fn repeated_code_lengths_fill_exactly_the_table() {
    let whole = repeated(&[(1, 0, 0), (1, 0, 0)]);
    assert_eq!(inflate(&whole, 5), Some(vec![148, 190, 148, 190, 148]));
    for past in [&[(1, 0, 0), (16, 0, 2)][..], &[(17, 0, 3)]] {
        assert_eq!(inflate(&repeated(past), 5), None);
    }
    let mut first = Packer::default();
    let mut codes = [4; 19];
    codes[..6].fill(5);
    first.header(257, 1, &codes);
    first.symbol(&codes, 16);
    first.bits(0, 60);
    assert_eq!(inflate(&first.bytes, 5), None, "nothing to repeat yet");
}

#[test]
fn a_file_has_as_many_blocks_as_its_size_allows() {
    let blocks = |empty: usize, times: usize, each: usize| {
        let (mut pack, data) = (Packer::default(), pattern(each));
        (0..empty).for_each(|_| pack.stored(false, b""));
        (1..=times).for_each(|at| pack.stored(at == times, &data));
        inflate(&pack.bytes, times * each).map(|out| out.len())
    };
    assert_eq!(blocks(0, 700, 55), Some(38_500));
    assert_eq!(blocks(0, 1_100, 64), Some(70_400));
    assert_eq!(blocks(1_024, 1, 64), Some(64));
    assert_eq!(blocks(1_025, 1, 64), None);
}

#[test]
fn stored_bytes_stop_at_the_size_and_must_match_their_check() {
    let mut pack = Packer::default();
    pack.stored(true, b"hi");
    assert_eq!(inflate(&pack.bytes, 2).as_deref(), Some(&b"hi"[..]));
    assert_eq!(inflate(&pack.bytes, 1), None);
    pack.bytes[3] ^= 1;
    assert_eq!(inflate(&pack.bytes, 2), None);
}
