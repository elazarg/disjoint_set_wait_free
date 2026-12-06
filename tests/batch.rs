#![cfg(target_has_atomic = "32")]

use disjoint_set_wait_free::{
    DisjointSet,
    Operation::{SameSet, Unite},
};
use petgraph::unionfind::UnionFind;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Barrier,
    thread,
};

fn size() -> usize {
    if cfg!(miri) { 128 } else { 1 << 20 }
}

#[test]
fn ordered_results_match_reference_across_batch_boundaries() {
    let n = size();
    let d = DisjointSet::new(n);
    let mut reference = UnionFind::<u32>::new(128);
    for len in [0, 1, 15, 16, 17, 32, 35, 129] {
        let ops: Vec<_> = (0..len)
            .map(|i| {
                let a = (i * 31 % 128) as u32;
                let b = (i * 71 % 128) as u32;
                match i % 4 {
                    0 => SameSet(a, b),
                    1 => Unite(a, b),
                    2 => Unite(b, a),
                    _ => SameSet(b, a),
                }
            })
            .collect();
        let mut out = vec![false; len];
        d.apply_batch(&ops, &mut out);
        for (op, r) in ops.into_iter().zip(out) {
            assert_eq!(
                r,
                match op {
                    SameSet(a, b) => reference.equiv(a, b),
                    Unite(a, b) => !reference.union(a, b),
                }
            );
        }
    }
}

#[test]
fn invalid_input_preserves_completed_prefix() {
    let d = DisjointSet::new(size());
    let mut ops = [SameSet(0, 1); 35];
    ops[0] = Unite(0, 1);
    ops[18] = Unite(1, u32::MAX);
    ops[19] = Unite(1, 2);
    let mut out = [false; 35];
    assert!(catch_unwind(AssertUnwindSafe(|| d.apply_batch(&ops, &mut out[..34]))).is_err());
    assert!(!d.same_set(0, 1));
    assert!(catch_unwind(AssertUnwindSafe(|| d.apply_batch(&ops, &mut out))).is_err());
    assert!(!out[0]);
    assert!(out[1..18].iter().all(|&r| r));
    assert!(out[18..].iter().all(|&r| !r));
    assert!(d.same_set(0, 1));
    assert!(!d.same_set(1, 2));
}

#[test]
fn competing_batches_merge_each_edge_once() {
    let d = DisjointSet::new(size());
    let gate = Barrier::new(2);
    thread::scope(|scope| {
        let workers = [false, true].map(|reverse| {
            let (gate, d) = (&gate, &d);
            scope.spawn(move || {
                let ops: Vec<_> = (0..32)
                    .flat_map(|i| {
                        let (a, b) = if reverse { (i + 1, i) } else { (i, i + 1) };
                        [Unite(a, b), SameSet(b, a)]
                    })
                    .collect();
                let mut results = vec![false; ops.len()];
                gate.wait();
                d.apply_batch(&ops, &mut results);
                results
            })
        });
        let [left, right] = workers.map(|worker| worker.join().unwrap());
        for i in (0..64).step_by(2) {
            assert_ne!(left[i], right[i]);
            assert!(left[i + 1] && right[i + 1]);
        }
    });
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", not(miri)))]
#[test]
fn huge_allocator_works_across_the_page_threshold() {
    use disjoint_set_wait_free::HugePageAllocator;
    use std::alloc::{Allocator, Layout};
    const PAGE: usize = 2 << 20;
    for (size, alignment) in [(0, 64), (PAGE - 1, 64), (PAGE, 64), (PAGE + 1, 2 * PAGE)] {
        let layout = Layout::from_size_align(size, alignment).unwrap();
        let block = HugePageAllocator.allocate(layout).unwrap();
        let ptr = block.cast::<u8>();
        assert_eq!(block.len(), size);
        assert_eq!(ptr.as_ptr().addr() % alignment, 0);
        if size >= PAGE {
            assert_eq!(ptr.as_ptr().addr() % PAGE, 0);
        }
        unsafe {
            HugePageAllocator.deallocate(ptr, layout);
        }
    }
    let d = DisjointSet::new_in(PAGE / 4, HugePageAllocator);
    assert!(!d.unite(0, PAGE / 4 - 1));
    assert!(d.same_set(PAGE / 4 - 1, 0));
}

#[test]
#[cfg(not(miri))]
fn mixed_batch_with_invalid_lookahead_completes_in_order() {
    let d = DisjointSet::new(1 << 22);
    let mut ops: Vec<_> = (0..300)
        .flat_map(|i| [Unite(i, i + 1), SameSet(0, i + 1)])
        .collect();
    ops[513] = SameSet(0, u32::MAX);
    let mut out = vec![false; ops.len()];
    assert!(catch_unwind(AssertUnwindSafe(|| d.apply_batch(&ops, &mut out))).is_err());
    for (i, &r) in out.iter().enumerate() {
        assert_eq!(r, i < 513 && i % 2 == 1);
    }
    assert!(d.same_set(0, 257));
    assert!(!d.same_set(0, 258));
}
