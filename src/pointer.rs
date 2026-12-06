use std::alloc::{Allocator, Global};
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering::SeqCst};

struct Node {
    parent: AtomicPtr<Node>,
}

impl Node {
    #[inline]
    fn parent(&self) -> &Node {
        // SAFETY: all parents point into the same fixed allocation. Construction
        // installs self-links before publication. Subsequent stores only copy a
        // live node's address. All references are bounded by a borrow of its owner.
        unsafe { &*self.parent.load(SeqCst) }
    }

    #[inline]
    fn replace_parent(&self, from: &Node, to: &Node) -> bool {
        self.parent
            .compare_exchange(
                ptr::from_ref(from).cast_mut(),
                ptr::from_ref(to).cast_mut(),
                SeqCst,
                SeqCst,
            )
            .is_ok()
    }

    #[inline]
    fn priority(&self) -> usize {
        // Odd multiplication permutes pointer-sized integers, preserving a
        // strict total order while dispersing consecutive arena addresses.
        (ptr::from_ref(self).addr()).wrapping_mul(0x9e3779b97f4a7c15u64 as usize)
    }
}

/// IDs are in `0..len` and belong to this instance. Threads may call both
/// operations through a shared reference. Each node stores one atomic pointer.
/// Operations are linearizable and use constant stack space. Wait-freedom
/// assumes bounded-step atomic pointer loads and strong compare-exchange.
pub struct PointerDisjointSet<A: Allocator = Global> {
    // The backing allocation stays in place when the owner moves. After links
    // are installed we never resize the vector or take mutable node references.
    nodes: Vec<Node, A>,
}

impl PointerDisjointSet {
    /// Creates `len` singleton sets using the global allocator.
    pub fn new(len: usize) -> Self {
        Self::new_in(len, Global)
    }
}

impl<A: Allocator> PointerDisjointSet<A> {
    /// Creates `len` singleton sets using the supplied allocator.
    pub fn new_in(len: usize, alloc: A) -> Self {
        let mut nodes = Vec::with_capacity_in(len, alloc);
        nodes.resize_with(len, || Node {
            parent: AtomicPtr::new(ptr::null_mut()),
        });
        for node in &nodes {
            node.parent.store(
                ptr::from_ref(node).cast_mut(),
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        Self { nodes }
    }

    /// Returns membership at one instant during the call. Panics for an invalid ID.
    #[inline]
    pub fn same_set(&self, a: usize, b: usize) -> bool {
        self.operate::<false>(a, b)
    }

    /// Returns false if this call merged two sets, true if already joined.
    /// Panics for an invalid ID.
    #[inline]
    pub fn unite(&self, a: usize, b: usize) -> bool {
        self.operate::<true>(a, b)
    }

    #[inline]
    fn operate<const MERGE: bool>(&self, a: usize, b: usize) -> bool {
        let (mut u, mut v) = (&self.nodes[a], &self.nodes[b]);
        loop {
            let pu = u.parent();
            let pv = v.parent();
            // Membership persists. A common parent witnesses connectivity at
            // the second load even if the first edge has since changed.
            if ptr::eq(pu, pv) {
                return true;
            }
            u = root(u, pu);
            v = root(v, pv);
            if ptr::eq(u, v) {
                return true;
            }
            if MERGE {
                if v.priority() < u.priority() {
                    std::mem::swap(&mut u, &mut v);
                }
                // A root cannot contain a higher-priority node. The successful
                // CAS therefore joins distinct sets at this instant, even if v
                // has moved. Strong CAS failure witnesses a permanent root loss.
                if u.replace_parent(u, v) {
                    return false;
                }
            } else if ptr::eq(u, u.parent()) {
                // u remained a root through the root observation for v, when
                // the two roots differed. Otherwise retry from the retired u.
                return false;
            }
        }
    }
}

#[inline]
fn root<'a>(mut u: &'a Node, mut parent: &'a Node) -> &'a Node {
    loop {
        let grandparent = parent.parent();
        if ptr::eq(parent, grandparent) {
            return parent;
        }
        // A successful split installs an ancestor in the forest of union links.
        // Either outcome advances along the originally observed edge. If that
        // edge was a self-link, its root just retired. It cannot do so twice.
        u.replace_parent(parent, grandparent);
        u = parent;
        parent = u.parent();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traverses_and_shortens_a_deep_chain() {
        let count = if cfg!(miri) { 128 } else { 200_000 };
        let sets = PointerDisjointSet::new(count);
        let mut ids: Vec<_> = (0..sets.nodes.len()).collect();
        ids.sort_unstable_by_key(|&i| sets.nodes[i].priority());
        for edge in ids.windows(2) {
            assert!(!sets.unite(edge[0], edge[1]));
        }
        let leaf = &sets.nodes[ids[0]];
        assert!(ptr::eq(leaf.parent(), &sets.nodes[ids[1]]));
        assert!(sets.same_set(ids[0], *ids.last().unwrap()));
        assert!(ptr::eq(leaf.parent(), &sets.nodes[ids[2]]));
    }
}
