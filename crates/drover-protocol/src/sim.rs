pub(crate) struct SplitMix64(u64);

impl SplitMix64 {
    pub(crate) const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(crate) const fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(crate) fn below(&mut self, bound: usize) -> usize {
        let Ok(bound) = u64::try_from(bound) else {
            return 0;
        };
        if bound == 0 {
            return 0;
        }
        usize::try_from(self.next_u64() % bound).unwrap_or_default()
    }

    pub(crate) fn chance(&mut self, numerator: usize, denominator: usize) -> bool {
        self.below(denominator) < numerator
    }

    pub(crate) fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        items.get(self.below(items.len()))
    }

    pub(crate) fn range_i64(&mut self, lo: i64, hi_inclusive: i64) -> i64 {
        let span = usize::try_from(hi_inclusive.saturating_sub(lo)).unwrap_or_default();
        lo.saturating_add(i64::try_from(self.below(span.saturating_add(1))).unwrap_or_default())
    }
}

pub(crate) fn cases(seed: u64, count: usize, mut body: impl FnMut(usize, &mut SplitMix64)) {
    let mut rng = SplitMix64::new(seed);
    for case in 0..count {
        body(case, &mut rng);
    }
}

pub(crate) fn check_all<T: Sync>(cases: &[T], check: impl Fn(usize, &T) + Sync) {
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..workers.min(cases.len()) {
            scope.spawn(|| {
                loop {
                    let case = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(input) = cases.get(case) else { break };
                    check(case, input);
                }
            });
        }
    });
}
