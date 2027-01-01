use proptest::collection::vec;
use proptest::prelude::*;

use super::*;

#[derive(Debug, Clone)]
enum Piece {
    Stored(Vec<u8>),
    Literals(Vec<u8>),
    Copy { length: usize, distance: usize },
}

fn piece() -> impl Strategy<Value = Piece> {
    prop_oneof![
        vec(any::<u8>(), 0..40).prop_map(Piece::Stored),
        vec(any::<u8>(), 1..40).prop_map(Piece::Literals),
        (0..29_usize, 0..12_usize).prop_map(|(length, distance)| Piece::Copy { length, distance }),
    ]
}

fn pack(pieces: &[Piece]) -> (Vec<u8>, Vec<u8>) {
    let (mut pack, mut out) = (Packer::default(), Vec::new());
    for piece in pieces {
        match piece {
            Piece::Stored(bytes) => {
                pack.stored(false, bytes);
                out.extend(bytes);
            }
            Piece::Literals(bytes) => {
                pack.bits(0b010, 3);
                for byte in bytes {
                    pack.symbol(&fixed(), usize::from(*byte));
                }
                pack.symbol(&fixed(), END);
                out.extend(bytes);
            }
            Piece::Copy { length, distance } => {
                let ((count, more), (back, further)) = (LENGTHS[*length], far(*distance));
                if back > out.len() {
                    continue;
                }
                pack.bits(0b010, 3);
                pack.symbol(&fixed(), 257 + length);
                pack.bits(0, more);
                pack.symbol(&DISTANCES, *distance);
                pack.bits(0, further);
                pack.symbol(&fixed(), END);
                let start = out.len() - back;
                (start..start + count).for_each(|at| out.push(out[at]));
            }
        }
    }
    pack.stored(true, b"");
    (pack.bytes, out)
}

proptest! {
    #[test]
    fn prop_packed_bytes_come_back_whole_and_never_past_their_size(pieces in vec(piece(), 0..8), spare in 0..5_usize) {
        let (packed, out) = pack(&pieces);
        prop_assert_eq!(inflate(&packed, out.len() + spare), Some(out.clone()));
        if let Some(short) = out.len().checked_sub(1) {
            prop_assert_eq!(inflate(&packed, short), None);
        }
    }

    #[test]
    fn prop_a_damaged_file_is_refused_or_stays_within_its_size(
        pieces in vec(piece(), 1..6),
        flips in vec((any::<prop::sample::Index>(), 1..=255_u8), 1..4),
        size in 0..600_usize,
    ) {
        let (mut packed, _) = pack(&pieces);
        for (at, bits) in flips {
            let at = at.index(packed.len());
            packed[at] ^= bits;
        }
        prop_assert!(inflate(&packed, size).is_none_or(|out| out.len() <= size));
    }

    #[test]
    fn prop_noise_is_refused_or_stays_within_its_size(noise in vec(any::<u8>(), 0..200), size in 0..600_usize) {
        prop_assert!(inflate(&noise, size).is_none_or(|out| out.len() <= size));
    }
}
