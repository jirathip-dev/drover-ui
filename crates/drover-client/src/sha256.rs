//! Pure-Rust FIPS 180-4 SHA-256 hasher (zero external dependencies, `#![forbid(unsafe_code)]`).

use std::io::Read;
use std::path::Path;

const INIT: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

const K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Streaming FIPS 180-4 SHA-256 hasher.
#[derive(Clone, Debug)]
pub struct Sha256Hasher {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Default for Sha256Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256Hasher {
    /// Creates a new SHA-256 hasher initialized to FIPS 180-4 IVs.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: INIT,
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    /// Feeds `data` into the hasher.
    pub fn update(&mut self, data: &[u8]) {
        self.total_len = self
            .total_len
            .wrapping_add(u64::try_from(data.len()).unwrap_or(u64::MAX));
        let mut rest = data;

        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            let take = rest.len().min(need);
            if let (Some(dst), Some(src)) = (self.buf.get_mut(self.buf_len..self.buf_len + take), rest.get(..take)) {
                dst.copy_from_slice(src);
            }
            self.buf_len += take;
            rest = rest.get(take..).unwrap_or(&[]);
            if self.buf_len == 64 {
                let block = self.buf;
                compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }

        let (blocks, rem) = rest.as_chunks::<64>();
        for block in blocks {
            compress(&mut self.state, block);
        }

        if !rem.is_empty() {
            if let Some(dst) = self.buf.get_mut(..rem.len()) {
                dst.copy_from_slice(rem);
            }
            self.buf_len = rem.len();
        }
    }

    /// Finishes the hash and returns the 32-byte digest.
    #[must_use]
    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        let mut pad = [0u8; 128];
        if let Some(first) = pad.first_mut() {
            *first = 0x80;
        }
        let rem = self.buf_len;
        let pad_len = if rem < 56 { 56 - rem } else { 120 - rem };
        if let Some(slice) = pad.get(..pad_len) {
            self.update(slice);
        }
        self.update(&bit_len.to_be_bytes());

        let mut out = [0u8; 32];
        let (out_words, _) = out.as_chunks_mut::<4>();
        for (word, slot) in self.state.iter().zip(out_words.iter_mut()) {
            *slot = word.to_be_bytes();
        }
        out
    }

    /// Finishes the hash and returns the 64-character lowercase hex digest.
    #[must_use]
    pub fn finalize_hex(self) -> String {
        const HEX: [char; 16] = [
            '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f',
        ];
        let digest = self.finalize();
        let mut hex = String::with_capacity(64);
        for byte in digest {
            if let Some(&hi) = HEX.get(usize::from(byte >> 4)) {
                hex.push(hi);
            }
            if let Some(&lo) = HEX.get(usize::from(byte & 0x0f)) {
                hex.push(lo);
            }
        }
        hex
    }
}

/// Computes the 64-character lowercase SHA-256 hex digest of `data`.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256Hasher::new();
    hasher.update(data);
    hasher.finalize_hex()
}

/// Streams a file from disk and returns its 64-character lowercase SHA-256 hex digest.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("opening {}: {e}", path.display()))?;
    let mut hasher = Sha256Hasher::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("reading {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            hasher.update(chunk);
        }
    }
    Ok(hasher.finalize_hex())
}

fn expand_schedule(block: &[u8; 64]) -> [u32; 64] {
    let mut schedule = [0u32; 64];
    let (words, _) = block.as_chunks::<4>();
    for (dst, bytes) in schedule.iter_mut().take(16).zip(words.iter()) {
        *dst = u32::from_be_bytes(*bytes);
    }
    for i in 16..64 {
        let w15 = schedule.get(i - 15).copied().unwrap_or(0);
        let w2 = schedule.get(i - 2).copied().unwrap_or(0);
        let w16 = schedule.get(i - 16).copied().unwrap_or(0);
        let w7 = schedule.get(i - 7).copied().unwrap_or(0);
        let s0 = w15.rotate_right(7) ^ w15.rotate_right(18) ^ (w15 >> 3);
        let s1 = w2.rotate_right(17) ^ w2.rotate_right(19) ^ (w2 >> 10);
        if let Some(slot) = schedule.get_mut(i) {
            *slot = w16.wrapping_add(s0).wrapping_add(w7).wrapping_add(s1);
        }
    }
    schedule
}

fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let schedule = expand_schedule(block);
    let [mut va, mut vb, mut vc, mut vd, mut ve, mut vf, mut vg, mut vh] = *state;

    for (&ki, &wi) in K.iter().zip(schedule.iter()) {
        let s1 = ve.rotate_right(6) ^ ve.rotate_right(11) ^ ve.rotate_right(25);
        let ch = (ve & vf) ^ ((!ve) & vg);
        let t1 = vh.wrapping_add(s1).wrapping_add(ch).wrapping_add(ki).wrapping_add(wi);
        let s0 = va.rotate_right(2) ^ va.rotate_right(13) ^ va.rotate_right(22);
        let maj = (va & vb) ^ (va & vc) ^ (vb & vc);
        let t2 = s0.wrapping_add(maj);

        vh = vg;
        vg = vf;
        vf = ve;
        ve = vd.wrapping_add(t1);
        vd = vc;
        vc = vb;
        vb = va;
        va = t1.wrapping_add(t2);
    }

    let delta = [va, vb, vc, vd, ve, vf, vg, vh];
    for (s, dv) in state.iter_mut().zip(delta) {
        *s = s.wrapping_add(dv);
    }
}
