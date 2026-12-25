use super::inflate;

const FIXED: &str = "cbc82f2a4e55c8409000";
const DYNAMIC: &str = "a590c90d04210c0413aac7d80603f927b60529ac8410479ffe080687687252cd38f46007450ec6622549059d1c11c5fa88641647b45c053c0fe6c7a627b9d89b39c864aba6d42482ddb48c4d25219253ecc93a2cf77aeb5d7df4ab2f48a8046992e30929a7a8d21a68a39996fb9a1be1068917aa6f40631ad6c806ef57226f1d4b59ad6e49ab5ab85e7947709c45f0fd37931f";
const EMPTY_FIXED: [u8; 5] = [2, 8, 32, 128, 0];

fn hex(text: &str) -> Vec<u8> {
    let pairs = text.as_bytes().chunks(2);
    let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    pairs.map(byte).collect()
}

#[test]
fn both_huffman_forms_are_read_and_stop_at_the_size() {
    let squares: String = (0..120).flat_map(|i| [(i * i % 97).to_string(), ",".into()]).collect();
    let (fixed, dynamic) = (hex(FIXED), hex(DYNAMIC));
    assert_eq!(inflate(&fixed, 17).as_deref(), Some(&b"horse horse horse"[..]));
    assert_eq!(inflate(&dynamic, squares.len()).as_deref(), Some(squares.as_bytes()));
    assert_eq!(inflate(b"\x01\x02\0\xfd\xffhi", 2).as_deref(), Some(&b"hi"[..]));
    assert_eq!(inflate(&dynamic, squares.len() - 1), None);
    assert_eq!(inflate(&fixed, 16), None);
    assert_eq!(inflate(&[&fixed[..], b"x"].concat(), 17), None);
    assert_eq!(inflate(b"\x07", 10), None);
    for end in 0..dynamic.len() {
        assert_eq!(inflate(dynamic.get(..end).unwrap(), squares.len()), None, "{end}");
    }
}

#[test]
fn too_many_blocks_that_add_nothing_are_refused() {
    for empty in [&EMPTY_FIXED[..], b"\0\0\0\xff\xff"] {
        let blocks = |times| [&empty.repeat(times)[..], &[3, 0]].concat();
        assert_eq!(inflate(&blocks(200), 0), Some(Vec::new()), "{empty:?}");
        assert_eq!(inflate(&blocks(1024), 0), None, "{empty:?}");
    }
}
