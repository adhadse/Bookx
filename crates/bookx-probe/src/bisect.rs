//! Delta debugging (Zeller's `ddmin`) over a set of candidates, with a bounded worker pool, a probe budget and
//! cancellation.
//!
//! The search space is "which candidates must be **kept** for the failure to show". The result is a
//! *1-minimal* failing configuration: removing any single remaining candidate makes the failure disappear.
//! For the common case of one culprit that is exactly the culprit, found in about `2·log2(n)` probes.
//!
//! Determinism: candidates are numbered `0..n`; within one round the batch of configurations is probed in
//! parallel but the **first failing one in order** is taken, so the result does not depend on which worker was
//! faster. Results are memoised by configuration.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::cancel::Cancel;

/// Whether the failure showed up in one configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The failure reproduced.
    Fail,
    /// The book behaved.
    Pass,
}

/// Why a search stopped early.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// `max_probes` or the time budget ran out.
    Exhausted,
    Cancelled,
    /// The engine cannot run; nothing can be learned.
    Unavailable(String),
}

/// A shared allowance of probes and time.
#[derive(Debug, Clone)]
pub struct Budget {
    max_probes: usize,
    deadline: Option<Instant>,
    used: Arc<AtomicUsize>,
    cancel: Cancel,
}

impl Budget {
    pub fn new(max_probes: usize, max_time: Option<Duration>, cancel: Cancel) -> Self {
        Budget {
            max_probes,
            deadline: max_time.map(|d| Instant::now() + d),
            used: Arc::new(AtomicUsize::new(0)),
            cancel,
        }
    }

    pub fn unlimited() -> Self {
        Budget::new(usize::MAX, None, Cancel::new())
    }

    /// Takes one probe from the allowance.
    pub fn take(&self) -> Result<(), Stop> {
        if self.cancel.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        if self.deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(Stop::Exhausted);
        }
        let n = self.used.fetch_add(1, Ordering::SeqCst);
        if n >= self.max_probes {
            self.used.fetch_sub(1, Ordering::SeqCst);
            return Err(Stop::Exhausted);
        }
        Ok(())
    }

    pub fn used(&self) -> usize {
        self.used.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) -> &Cancel {
        &self.cancel
    }
}

/// Runs `f` on every item with at most `jobs` threads; results keep the order of `items`.
pub fn parallel_map<T: Sync, R: Send>(
    items: &[T],
    jobs: usize,
    f: &(dyn Fn(&T) -> R + Sync),
) -> Vec<R> {
    let jobs = jobs.clamp(1, items.len().max(1));
    if jobs == 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= items.len() {
                        break;
                    }
                    let r = f(&items[i]);
                    *slots[i].lock().expect("slot") = Some(r);
                }
            });
        }
    });
    slots
        .into_iter()
        .map(|m| m.into_inner().expect("slot").expect("every slot filled"))
        .collect()
}

/// The outcome of a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DdResult {
    /// Indices that must be kept (sorted). With `complete == false` this is the smallest failing set found so far.
    pub minimal: Vec<usize>,
    pub complete: bool,
    pub stop: Option<Stop>,
    pub probes: usize,
}

/// A probe of one configuration (sorted indices to keep).
pub type TestFn<'a> = dyn Fn(&[usize]) -> Result<Verdict, Stop> + Sync + 'a;

/// ddmin over the candidates `0..n`. `test` must say [`Verdict::Fail`] for the full set (the caller has checked).
pub fn ddmin(n: usize, jobs: usize, test: &TestFn<'_>) -> DdResult {
    let memo: Mutex<HashMap<Vec<usize>, Verdict>> = Mutex::new(HashMap::new());
    let calls = AtomicUsize::new(0);
    let run = |cfg: &Vec<usize>| -> Result<Verdict, Stop> {
        if let Some(v) = memo.lock().expect("memo").get(cfg) {
            return Ok(*v);
        }
        calls.fetch_add(1, Ordering::SeqCst);
        let v = test(cfg)?;
        memo.lock().expect("memo").insert(cfg.clone(), v);
        Ok(v)
    };
    let finish = |current: Vec<usize>, stop: Option<Stop>, calls: &AtomicUsize| DdResult {
        complete: stop.is_none(),
        minimal: current,
        stop,
        probes: calls.load(Ordering::SeqCst),
    };

    let mut current: Vec<usize> = (0..n).collect();
    if n == 0 {
        return finish(current, None, &calls);
    }
    // does it fail with nothing at all? then no candidate matters
    match run(&Vec::new()) {
        Ok(Verdict::Fail) => return finish(Vec::new(), None, &calls),
        Ok(Verdict::Pass) => {}
        Err(s) => return finish(current, Some(s), &calls),
    }
    let mut granularity = 2usize;
    // `batch` returns the first failing config of the list, in order
    let batch = |cfgs: &[Vec<usize>]| -> Result<Option<usize>, Stop> {
        let results = parallel_map(cfgs, jobs, &|c| run(c));
        let mut first = None;
        let mut err = None;
        for (i, r) in results.into_iter().enumerate() {
            match r {
                Ok(Verdict::Fail) if first.is_none() => first = Some(i),
                Err(s) if err.is_none() => err = Some(s),
                _ => {}
            }
        }
        // a failing configuration that was found is still valid even if another probe ran out of budget
        match (first, err) {
            (Some(i), _) => Ok(Some(i)),
            (None, Some(e)) => Err(e),
            (None, None) => Ok(None),
        }
    };
    while current.len() >= 2 {
        let len = current.len();
        let chunk = len.div_ceil(granularity);
        let subsets: Vec<Vec<usize>> = current.chunks(chunk).map(|c| c.to_vec()).collect();
        match batch(&subsets) {
            Ok(Some(i)) => {
                current = subsets[i].clone();
                granularity = 2;
                continue;
            }
            Ok(None) => {}
            Err(s) => return finish(current, Some(s), &calls),
        }
        if subsets.len() > 2 || granularity > 2 {
            let complements: Vec<Vec<usize>> = (0..subsets.len())
                .map(|skip| {
                    subsets
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != skip)
                        .flat_map(|(_, s)| s.iter().copied())
                        .collect()
                })
                .collect();
            match batch(&complements) {
                Ok(Some(i)) => {
                    current = complements[i].clone();
                    granularity = granularity.saturating_sub(1).max(2);
                    continue;
                }
                Ok(None) => {}
                Err(s) => return finish(current, Some(s), &calls),
            }
        }
        if granularity >= len {
            break;
        }
        granularity = (granularity * 2).min(len);
    }
    finish(current, None, &calls)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Deterministic xorshift for the property tests.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    fn fails_iff_superset(
        culprits: BTreeSet<usize>,
    ) -> impl Fn(&[usize]) -> Result<Verdict, Stop> + Sync {
        move |cfg: &[usize]| {
            let have: BTreeSet<usize> = cfg.iter().copied().collect();
            Ok(if culprits.is_subset(&have) {
                Verdict::Fail
            } else {
                Verdict::Pass
            })
        }
    }

    #[test]
    fn finds_a_single_culprit_in_few_probes() {
        for n in [1usize, 2, 7, 66, 200] {
            for c in [0, n / 2, n - 1] {
                let test = fails_iff_superset([c].into_iter().collect());
                let r = ddmin(n, 4, &test);
                assert_eq!(r.minimal, vec![c], "n={n} c={c}");
                assert!(r.complete);
                let bound = 2 * (usize::BITS - n.leading_zeros()) as usize + 4;
                assert!(
                    r.probes <= bound * 2,
                    "n={n} c={c} probes={} bound={bound}",
                    r.probes
                );
            }
        }
    }

    #[test]
    fn property_monotone_failures_give_exactly_the_culprit_set() {
        let mut rng = Rng(0x9E3779B97F4A7C15);
        for _ in 0..200 {
            let n = 1 + rng.below(40);
            let k = 1 + rng.below(n.min(4));
            let culprits: BTreeSet<usize> = (0..k).map(|_| rng.below(n)).collect();
            let test = fails_iff_superset(culprits.clone());
            let r = ddmin(n, 3, &test);
            assert_eq!(r.minimal.iter().copied().collect::<BTreeSet<_>>(), culprits);
        }
    }

    #[test]
    fn property_non_monotone_results_are_one_minimal() {
        // fails when an odd number of "marked" candidates is kept: not monotone, but ddmin must still end 1-minimal
        let mut rng = Rng(12345);
        for _ in 0..200 {
            let n = 2 + rng.below(30);
            let marked: BTreeSet<usize> = (0..n).filter(|_| rng.below(3) == 0).collect();
            let test = |cfg: &[usize]| -> Result<Verdict, Stop> {
                let c = cfg.iter().filter(|i| marked.contains(i)).count();
                Ok(if c % 2 == 1 || cfg.len() == n {
                    Verdict::Fail
                } else {
                    Verdict::Pass
                })
            };
            let r = ddmin(n, 2, &test);
            assert!(test(&r.minimal).unwrap() == Verdict::Fail);
            for skip in 0..r.minimal.len() {
                let mut less = r.minimal.clone();
                less.remove(skip);
                assert_eq!(
                    test(&less).unwrap(),
                    Verdict::Pass,
                    "not 1-minimal: {:?}",
                    r.minimal
                );
            }
        }
    }

    #[test]
    fn independent_of_the_number_of_workers() {
        let culprits: BTreeSet<usize> = [3, 17, 40].into_iter().collect();
        let t = fails_iff_superset(culprits);
        let a = ddmin(60, 1, &t);
        let b = ddmin(60, 8, &t);
        assert_eq!(a.minimal, b.minimal);
        assert_eq!(a.probes, b.probes);
    }

    #[test]
    fn failure_without_any_candidates_is_reported_as_empty() {
        let r = ddmin(10, 2, &|_: &[usize]| Ok(Verdict::Fail));
        assert!(r.minimal.is_empty() && r.complete);
    }

    #[test]
    fn budget_exhaustion_returns_the_best_so_far() {
        let budget = Budget::new(5, None, Cancel::new());
        let culprits: BTreeSet<usize> = [41].into_iter().collect();
        let inner = fails_iff_superset(culprits);
        let t = |cfg: &[usize]| {
            budget.take()?;
            inner(cfg)
        };
        let r = ddmin(100, 1, &t);
        assert!(!r.complete);
        assert_eq!(r.stop, Some(Stop::Exhausted));
        assert!(r.minimal.contains(&41), "{:?}", r.minimal);
        assert!(r.minimal.len() < 100);
        assert!(budget.used() <= 5);
    }

    #[test]
    fn cancellation_stops_the_search() {
        let cancel = Cancel::new();
        let budget = Budget::new(usize::MAX, None, cancel.clone());
        let calls = AtomicUsize::new(0);
        let t = |cfg: &[usize]| {
            budget.take()?;
            if calls.fetch_add(1, Ordering::SeqCst) == 3 {
                cancel.cancel();
            }
            Ok(if cfg.contains(&5) {
                Verdict::Fail
            } else {
                Verdict::Pass
            })
        };
        let r = ddmin(1000, 1, &t);
        assert_eq!(r.stop, Some(Stop::Cancelled));
        assert!(!r.complete);
        assert!(calls.load(Ordering::SeqCst) <= 6);
    }

    #[test]
    fn an_unavailable_engine_aborts() {
        let t = |_: &[usize]| Err(Stop::Unavailable("no engine".into()));
        let r = ddmin(10, 2, &t);
        assert_eq!(r.stop, Some(Stop::Unavailable("no engine".into())));
    }

    #[test]
    fn time_budget_is_honoured() {
        let b = Budget::new(usize::MAX, Some(Duration::from_millis(1)), Cancel::new());
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(b.take(), Err(Stop::Exhausted));
    }

    #[test]
    fn parallel_map_keeps_order_and_bounds_workers() {
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let items: Vec<usize> = (0..20).collect();
        let out = parallel_map(&items, 3, &|i| {
            let a = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(a, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(5));
            active.fetch_sub(1, Ordering::SeqCst);
            i * 2
        });
        assert_eq!(out, (0..20).map(|i| i * 2).collect::<Vec<_>>());
        assert!(peak.load(Ordering::SeqCst) <= 3);
        assert!(parallel_map::<usize, usize>(&[], 4, &|i| *i).is_empty());
    }
}
