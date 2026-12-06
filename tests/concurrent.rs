#![cfg(target_has_atomic = "32")]

use disjoint_set_wait_free::{DisjointSet, PointerDisjointSet};
#[cfg(all(target_arch = "x86_64", not(miri)))]
#[path = "../benches/support/x86.rs"]
mod x86;
use std::alloc::System;
use std::sync::{
    Barrier,
    atomic::{AtomicUsize, Ordering::SeqCst},
};
use std::thread;

#[test]
fn ids_and_allocator() {
    let empty = PointerDisjointSet::new(0);
    assert!(std::panic::catch_unwind(|| empty.same_set(0, 0)).is_err());
    let sets = PointerDisjointSet::new_in(3, System);
    assert!(!sets.same_set(0, 1));
    assert!(!sets.unite(1, 0));
    assert!(sets.unite(0, 1));
    assert!(sets.same_set(0, 1));
    assert!(!sets.same_set(0, 2));
    assert!(std::panic::catch_unwind(|| sets.unite(1, 3)).is_err());
}

#[test]
fn compact_bounds_and_allocator() {
    let empty = DisjointSet::new_in(0, System);
    assert!(std::panic::catch_unwind(|| empty.same_set(0, 0)).is_err());
    let sets = DisjointSet::new_in(3, System);
    assert!(std::panic::catch_unwind(|| sets.unite(1, 3)).is_err());
    assert!(!sets.same_set(1, 2));
    #[cfg(target_pointer_width = "64")]
    assert!(std::panic::catch_unwind(|| DisjointSet::new(u32::MAX as usize + 2)).is_err());
}

#[test]
fn compact_compresses_a_deep_tree_under_readers() {
    let count = if cfg!(miri) { 16 } else { 100_000 };
    let sets = DisjointSet::new(count);
    let mut ids: Vec<_> = (0..count).collect();
    ids.sort_unstable_by_key(|&id| (id as u32).wrapping_mul(0x9e3779b9));
    for edge in ids.windows(2) {
        assert!(!sets.unite(edge[0], edge[1]));
    }
    let gate = Barrier::new(4);
    thread::scope(|scope| {
        for offset in 0..4 {
            let (ids, sets, gate) = (&ids, &sets, &gate);
            scope.spawn(move || {
                gate.wait();
                for i in (offset..ids.len()).step_by(4) {
                    assert!(sets.same_set(ids[i], ids[ids.len() - 1 - i]));
                }
            });
        }
    });
}

trait Sets: Sync {
    fn new(n: usize) -> Self;
    fn same_set(&self, a: usize, b: usize) -> bool;
    fn unite(&self, a: usize, b: usize) -> bool;
}
macro_rules! test_set {
    ($t:ty) => {
        impl Sets for $t {
            fn new(n: usize) -> Self {
                <$t>::new(n)
            }
            fn same_set(&self, a: usize, b: usize) -> bool {
                self.same_set(a, b)
            }
            fn unite(&self, a: usize, b: usize) -> bool {
                self.unite(a, b)
            }
        }
    };
}
test_set!(PointerDisjointSet);
test_set!(DisjointSet);
#[cfg(all(target_arch = "x86_64", not(miri)))]
test_set!(x86::AssemblySet);

#[test]
fn contended_edges() {
    each_edge_merges_once::<PointerDisjointSet>();
    each_edge_merges_once::<DisjointSet>();
    #[cfg(all(target_arch = "x86_64", not(miri)))]
    each_edge_merges_once::<x86::AssemblySet>();
}

fn each_edge_merges_once<S: Sets>() {
    const EDGES: usize = if cfg!(miri) { 32 } else { 8192 };
    let sets = S::new(EDGES + 2);
    let start = Barrier::new(4);
    thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|worker| {
                let (sets, start) = (&sets, &start);
                scope.spawn(move || {
                    start.wait();
                    let mut merges = 0;
                    for i in 0..EDGES {
                        let (a, b) = if worker % 2 == 0 {
                            (i, i + 1)
                        } else {
                            (i + 1, i)
                        };
                        merges += usize::from(!sets.unite(a, b));
                        assert!(sets.same_set(a, b));
                        assert!(!sets.same_set(a, EDGES + 1));
                    }
                    merges
                })
            })
            .collect();
        assert_eq!(
            workers
                .into_iter()
                .map(|w| w.join().unwrap())
                .sum::<usize>(),
            EDGES
        );
    });
    assert!(sets.same_set(0, EDGES));
}

#[derive(Clone, Copy, Debug)]
struct Event {
    a: usize,
    b: usize,
    merge: bool,
    start: usize,
    end: usize,
    result: bool,
}

// Exhaust all serial orders compatible with the observed invocation/return times.
fn linearizable(events: &[Event], remaining: usize, groups: [usize; 4]) -> bool {
    if remaining == 0 {
        return true;
    }
    for (i, e) in events.iter().enumerate() {
        let bit = 1 << i;
        if remaining & bit == 0 {
            continue;
        }
        if events
            .iter()
            .enumerate()
            .any(|(j, other)| remaining & (1 << j) != 0 && other.end < e.start)
        {
            continue;
        }
        let (a, b) = (groups[e.a], groups[e.b]);
        if (a == b) != e.result {
            continue;
        }
        let next = groups.map(|g| if e.merge && g == a { b } else { g });
        if linearizable(events, remaining ^ bit, next) {
            return true;
        }
    }
    false
}

#[test]
fn mixed_operations_match_a_sequential_history() {
    histories::<PointerDisjointSet>();
    histories::<DisjointSet>();
    #[cfg(all(target_arch = "x86_64", not(miri)))]
    histories::<x86::AssemblySet>();
}

fn histories<S: Sets>() {
    let mut state = 0x3c714ab9_u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for _ in 0..if cfg!(miri) { 4 } else { 128 } {
        let sets = S::new(4);
        let start = Barrier::new(3);
        let clock = AtomicUsize::new(0);
        let history = thread::scope(|scope| {
            let mut workers = Vec::new();
            for _ in 0..3 {
                let ops = std::array::from_fn::<_, 3, _>(|_| {
                    (
                        (next() % 4) as usize,
                        (next() % 4) as usize,
                        next() % 2 == 0,
                    )
                });
                let (sets, clock, start) = (&sets, &clock, &start);
                workers.push(scope.spawn(move || {
                    start.wait();
                    ops.map(|(a, b, merge)| {
                        let start = clock.fetch_add(1, SeqCst);
                        let result = if merge {
                            sets.unite(a, b)
                        } else {
                            sets.same_set(a, b)
                        };
                        let end = clock.fetch_add(1, SeqCst);
                        Event {
                            a,
                            b,
                            merge,
                            start,
                            end,
                            result,
                        }
                    })
                }));
            }
            workers
                .into_iter()
                .flat_map(|w| w.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert!(
            linearizable(&history, (1 << history.len()) - 1, [0, 1, 2, 3]),
            "{history:?}"
        );
    }
}

#[test]
fn moving_the_owner_preserves_links() {
    let sets = PointerDisjointSet::new(4);
    assert!(!sets.unite(0, 1));
    let sets = thread::spawn(move || {
        assert!(!sets.unite(1, 2));
        assert!(sets.same_set(0, 2));
        sets
    })
    .join()
    .unwrap();
    assert!(sets.unite(2, 0));
    assert!(!sets.same_set(2, 3));
}
