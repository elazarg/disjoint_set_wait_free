use std::alloc::{Allocator, Global};
use std::sync::atomic::{
    AtomicU32,
    Ordering::{Release, SeqCst},
};

/// One operation on the IDs of a [`DisjointSet`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    /// Reports whether the IDs are connected.
    SameSet(u32, u32),
    /// Joins the sets. Returns false if this operation merged them.
    Unite(u32, u32),
}

#[cfg(all(target_arch = "x86_64", not(miri)))]
impl Operation {
    #[inline]
    fn ids(self) -> (u32, u32) {
        match self {
            Self::SameSet(a, b) | Self::Unite(a, b) => (a, b),
        }
    }
}

/// Concurrent union-find with four bytes of parent storage per element.
/// IDs are local to a fixed arena, and every valid ID must fit in a `u32`.
/// Both operations are linearizable and use constant stack space. The step
/// bound assumes bounded-step atomic loads, stores, and strong CAS.
pub struct DisjointSet<A: Allocator = Global> {
    parents: Vec<AtomicU32, A>,
}

impl DisjointSet {
    /// Creates `len` singleton sets using the global allocator.
    pub fn new(len: usize) -> Self {
        Self::new_in(len, Global)
    }
}

impl<A: Allocator> DisjointSet<A> {
    /// Creates singleton sets with the supplied allocator. Panics if the
    /// largest ID exceeds `u32::MAX`.
    pub fn new_in(len: usize, alloc: A) -> Self {
        assert!(
            u32::try_from(len.saturating_sub(1)).is_ok(),
            "element ID exceeds u32"
        );
        let mut parents = Vec::with_capacity_in(len, alloc);
        parents.extend((0..len).map(|i| AtomicU32::new(i as u32)));
        Self { parents }
    }

    /// Returns membership at one instant during the call. Panics for an invalid ID.
    #[inline]
    pub fn same_set(&self, a: usize, b: usize) -> bool {
        self.operate::<false>(a, b)
    }

    /// Returns false for the call that merges two sets, true if already joined.
    /// Panics for an invalid ID.
    #[inline]
    pub fn unite(&self, a: usize, b: usize) -> bool {
        self.operate::<true>(a, b)
    }

    /// Executes operations in slice order and writes one scalar result per operation.
    /// Other threads can interleave between operations. Each hint costs bounded
    /// work and only affects the cache. Each result therefore has the scalar
    /// operation's linearization point. Under the same atomic assumptions,
    /// the batch's step bound is the sum of the individual bounds plus linear
    /// overhead. This method allocates no memory.
    ///
    /// # Panics
    /// Unequal slice lengths panic before execution. An invalid ID panics at its
    /// operation, after writing all preceding results.
    pub fn apply_batch(&self, operations: &[Operation], results: &mut [bool]) {
        assert_eq!(operations.len(), results.len(), "one result per operation");
        #[cfg(all(target_arch = "x86_64", not(miri)))]
        let (operations, results) = {
            // The second prefetch pays off on long mixed traces with large
            // arenas. Sample only operation tags. This choice affects timing
            // alone, even if the mix changes immediately after the sample.
            let mixed = self.parents.len() >= 1 << 22 && operations.len() >= 512 && {
                let unions = operations[..32]
                    .iter()
                    .filter(|op| matches!(op, Operation::Unite(..)))
                    .count();
                (8..=24).contains(&unions)
            };
            let processed = if mixed {
                self.prefetch_batch::<48, 12>(operations, results)
            } else if self.parents.len() >= 1 << 20 {
                self.prefetch_batch::<16, 0>(operations, results)
            } else {
                0
            };
            (&operations[processed..], &mut results[processed..])
        };
        for (&op, result) in operations.iter().zip(results) {
            *result = self.apply_one(op);
        }
    }

    #[cfg(all(target_arch = "x86_64", not(miri)))]
    #[inline]
    fn prefetch_batch<const FAR: usize, const NEAR: usize>(
        &self,
        ops: &[Operation],
        results: &mut [bool],
    ) -> usize {
        let count = ops.len().saturating_sub(FAR);
        for (i, (&future, result)) in ops.iter().skip(FAR).zip(results).enumerate() {
            let (a, b) = future.ids();
            self.prefetch(a);
            self.prefetch(b);
            if NEAR != 0 {
                let (a, b) = ops[i + NEAR].ids();
                for id in [a, b] {
                    if let Some(slot) = self.parents.get(id as usize) {
                        // A stale parent is a valid cache hint. Execution reloads
                        // both arguments and performs all scalar root checks.
                        self.prefetch(slot.load(std::sync::atomic::Ordering::Relaxed));
                    }
                }
            }
            *result = self.apply_one(ops[i]);
        }
        count
    }

    #[cfg(all(target_arch = "x86_64", not(miri)))]
    #[inline]
    fn prefetch(&self, id: u32) {
        use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
        if let Some(parent) = self.parents.get(id as usize) {
            // SAFETY: x86-64 includes SSE. The address belongs to the live
            // arena. This cache hint neither reads a Rust value nor changes a
            // parent. Only the scalar operation determines its result.
            unsafe { _mm_prefetch::<_MM_HINT_T0>(std::ptr::from_ref(parent).cast()) }
        }
    }

    #[inline]
    fn apply_one(&self, op: Operation) -> bool {
        match op {
            Operation::SameSet(a, b) => {
                self.same_set(usize::try_from(a).unwrap(), usize::try_from(b).unwrap())
            }
            Operation::Unite(a, b) => {
                self.unite(usize::try_from(a).unwrap(), usize::try_from(b).unwrap())
            }
        }
    }

    #[inline]
    fn operate<const MERGE: bool>(&self, a: usize, b: usize) -> bool {
        let mut p = self.parents[a].load(SeqCst);
        let mut q = self.parents[b].load(SeqCst);
        let (mut u, mut v) = (a as u32, b as u32);
        loop {
            // Links only merge sets. Observing a shared ancestor witnesses
            // connectivity, even if one of the sampled edges has since changed.
            if p == q {
                return true;
            }

            // Independent loads let the processor follow both paths in parallel.
            let gp = self.entry(p).load(SeqCst);
            let gq = self.entry(q).load(SeqCst);
            if gp == p && gq == q {
                if MERGE {
                    // Odd multiplication gives distinct immutable priorities.
                    // A root cannot contain a node with higher priority.
                    if p.wrapping_mul(0x9e3779b9) > q.wrapping_mul(0x9e3779b9) {
                        std::mem::swap(&mut p, &mut q);
                    }
                    if self.entry(p).compare_exchange(p, q, SeqCst, SeqCst).is_ok() {
                        return false; // The CAS linearizes the merge.
                    }
                } else if self.entry(p).load(SeqCst) == p {
                    // p was still a root when we observed q as a distinct root.
                    return false;
                }
                // Strong CAS or validation failure witnesses a retired root.
                u = p;
                v = q;
                p = self.entry(u).load(SeqCst);
                q = self.entry(v).load(SeqCst);
            } else {
                // In the forest of original union links, gp is a permanent
                // proper ancestor of u when gp != p. A racing shortcut may
                // already point higher; overwriting it preserves ancestry.
                // Even if u == p, gp != p proves u has already lost root status.
                // Release pairs with the acquiring loads that follow shortcuts.
                if gp != p {
                    self.entry(u).store(gp, Release);
                }
                if gq != q {
                    self.entry(v).store(gq, Release);
                }
                // At least one parent cursor advances strictly in priority.
                // Finite paths and permanent root losses bound our own steps.
                (u, v) = (p, q);
                (p, q) = (gp, gq);
            }
        }
    }

    #[inline]
    fn entry(&self, id: u32) -> &AtomicU32 {
        // SAFETY: initial indices were bounds-checked by slice indexing.
        // Initialization writes only valid IDs. Merges and shortcuts copy
        // IDs observed in this same fixed allocation.
        unsafe { self.parents.get_unchecked(id as usize) }
    }
}
