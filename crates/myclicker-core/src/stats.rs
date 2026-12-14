//! Timing statistics: a fixed-size latency histogram for the engine and exact
//! percentiles for benchmarks.

use std::fmt;

/// Bucket layout: 10 µs steps up to 1 ms, 100 µs steps up to 10 ms,
/// 1 ms steps up to 100 ms, then one overflow bucket.
const FINE: usize = 100; // 0..1 ms
const MID: usize = 90; // 1..10 ms
const COARSE: usize = 90; // 10..100 ms
const BUCKETS: usize = FINE + MID + COARSE + 1;

/// Constant-memory histogram of non-negative durations in nanoseconds.
#[derive(Clone, PartialEq, Eq)]
pub struct LatencyHistogram {
    buckets: [u32; BUCKETS],
    count: u64,
    sum_ns: u128,
    min_ns: u64,
    max_ns: u64,
}

impl Default for LatencyHistogram {
    fn default() -> Self {
        LatencyHistogram { buckets: [0; BUCKETS], count: 0, sum_ns: 0, min_ns: u64::MAX, max_ns: 0 }
    }
}

impl fmt::Debug for LatencyHistogram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LatencyHistogram").field("summary", &self.summary()).finish()
    }
}

fn bucket_of(ns: u64) -> usize {
    const US: u64 = 1_000;
    if ns < 1_000 * US {
        (ns / (10 * US)) as usize
    } else if ns < 10_000 * US {
        FINE + ((ns - 1_000 * US) / (100 * US)) as usize
    } else if ns < 100_000 * US {
        FINE + MID + ((ns - 10_000 * US) / (1_000 * US)) as usize
    } else {
        BUCKETS - 1
    }
}

/// Upper edge of a bucket in nanoseconds (overflow bucket reports `max`).
fn bucket_upper(i: usize, max: u64) -> u64 {
    const US: u64 = 1_000;
    if i < FINE {
        (i as u64 + 1) * 10 * US
    } else if i < FINE + MID {
        1_000 * US + (i - FINE + 1) as u64 * 100 * US
    } else if i < FINE + MID + COARSE {
        10_000 * US + (i - FINE - MID + 1) as u64 * 1_000 * US
    } else {
        max
    }
}

impl LatencyHistogram {
    /// Records one sample.
    pub fn record(&mut self, ns: u64) {
        let b = bucket_of(ns);
        self.buckets[b] = self.buckets[b].saturating_add(1);
        self.count += 1;
        self.sum_ns += u128::from(ns);
        self.min_ns = self.min_ns.min(ns);
        self.max_ns = self.max_ns.max(ns);
    }

    /// Number of samples.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Approximate percentile (`p` in 0..=100): the upper edge of the bucket
    /// that contains it, clamped to the observed maximum.
    pub fn percentile(&self, p: f64) -> u64 {
        if self.count == 0 {
            return 0;
        }
        let rank = ((p.clamp(0.0, 100.0) / 100.0) * self.count as f64).ceil().max(1.0) as u64;
        let mut seen = 0u64;
        for (i, &n) in self.buckets.iter().enumerate() {
            seen += u64::from(n);
            if seen >= rank {
                return bucket_upper(i, self.max_ns).min(self.max_ns);
            }
        }
        self.max_ns
    }

    /// Summary for display.
    pub fn summary(&self) -> Summary {
        if self.count == 0 {
            return Summary::default();
        }
        Summary {
            count: self.count,
            min_ns: self.min_ns,
            max_ns: self.max_ns,
            mean_ns: (self.sum_ns / u128::from(self.count)) as u64,
            p50_ns: self.percentile(50.0),
            p95_ns: self.percentile(95.0),
            p99_ns: self.percentile(99.0),
        }
    }
}

/// Distribution summary in nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Samples.
    pub count: u64,
    /// Minimum.
    pub min_ns: u64,
    /// Maximum.
    pub max_ns: u64,
    /// Arithmetic mean.
    pub mean_ns: u64,
    /// Median.
    pub p50_ns: u64,
    /// 95th percentile.
    pub p95_ns: u64,
    /// 99th percentile.
    pub p99_ns: u64,
}

/// Exact nearest-rank percentile of `sorted` (must be sorted ascending).
pub fn percentile_sorted(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = ((p.clamp(0.0, 100.0) / 100.0) * sorted.len() as f64).ceil().max(1.0) as usize;
    sorted[rank.min(sorted.len()) - 1]
}

/// Exact summary of a sample set (sorts a copy).
pub fn summarize(samples: &[u64]) -> Summary {
    if samples.is_empty() {
        return Summary::default();
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let sum: u128 = sorted.iter().map(|&v| u128::from(v)).sum();
    Summary {
        count: sorted.len() as u64,
        min_ns: sorted[0],
        max_ns: sorted[sorted.len() - 1],
        mean_ns: (sum / sorted.len() as u128) as u64,
        p50_ns: percentile_sorted(&sorted, 50.0),
        p95_ns: percentile_sorted(&sorted, 95.0),
        p99_ns: percentile_sorted(&sorted, 99.0),
    }
}

/// Formats nanoseconds as milliseconds with three decimals: `1.234 ms`.
pub fn fmt_ms(ns: u64) -> String {
    format!("{}.{:03} ms", ns / 1_000_000, (ns % 1_000_000) / 1_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_percentiles() {
        let v: Vec<u64> = (1..=100).collect();
        let s = summarize(&v);
        assert_eq!(s.p50_ns, 50);
        assert_eq!(s.p95_ns, 95);
        assert_eq!(s.p99_ns, 99);
        assert_eq!(s.min_ns, 1);
        assert_eq!(s.max_ns, 100);
        assert_eq!(s.mean_ns, 50);
        assert_eq!(summarize(&[]), Summary::default());
        assert_eq!(percentile_sorted(&[7], 99.0), 7);
    }

    #[test]
    fn histogram_buckets_and_percentiles() {
        let mut h = LatencyHistogram::default();
        for _ in 0..90 {
            h.record(5_000); // 5 µs
        }
        for _ in 0..9 {
            h.record(2_500_000); // 2.5 ms
        }
        h.record(250_000_000); // 250 ms
        let s = h.summary();
        assert_eq!(s.count, 100);
        assert_eq!(s.p50_ns, 10_000); // upper edge of the 0..10 µs bucket
        assert_eq!(s.p95_ns, 2_600_000);
        assert_eq!(s.p99_ns, 2_600_000);
        assert_eq!(s.max_ns, 250_000_000);
        assert_eq!(h.percentile(100.0), 250_000_000);
        assert_eq!(LatencyHistogram::default().summary(), Summary::default());
    }

    #[test]
    fn bucket_edges_are_monotonic() {
        let mut last = 0;
        for i in 0..BUCKETS - 1 {
            let up = bucket_upper(i, u64::MAX);
            assert!(up > last);
            assert_eq!(bucket_of(up - 1), i);
            last = up;
        }
    }

    #[test]
    fn formats_ms() {
        assert_eq!(fmt_ms(1_234_567), "1.234 ms");
        assert_eq!(fmt_ms(999), "0.000 ms");
    }
}
