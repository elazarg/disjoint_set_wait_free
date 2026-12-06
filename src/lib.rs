//! Concurrent union-find for a fixed set of integer IDs.
//!
//! ```
//! use disjoint_set_wait_free::DisjointSet;
//!
//! let sets = DisjointSet::new(3);
//! assert!(!sets.unite(0, 2)); // this call merged two sets
//! assert!(sets.unite(2, 0));  // already connected
//! assert!(sets.same_set(0, 2));
//! assert!(!sets.same_set(0, 1));
//! ```
//!
//! [`DisjointSet`] uses four bytes per element on targets with 32-bit atomics.
//! It supports IDs through `u32::MAX` and accepts batches through
//! `apply_batch`. [`PointerDisjointSet`] supports pointer-sized IDs and is
//! the default on targets that only provide pointer atomics.
//!
//! Each operation is linearizable and uses constant stack space. Wait-freedom
//! assumes bounded-step atomic loads, stores, and strong compare-exchange.
//! The implementations use one-try splitting from
//! [Jayanti and Tarjan, §3](https://arxiv.org/abs/1612.01514).

#[cfg(target_has_atomic = "32")]
mod compact;
#[cfg(target_has_atomic = "32")]
pub use compact::DisjointSet as CompactDisjointSet;
#[cfg(target_has_atomic = "32")]
pub use compact::{DisjointSet, Operation};

mod pointer;
pub use pointer::PointerDisjointSet;
#[cfg(not(target_has_atomic = "32"))]
pub use pointer::PointerDisjointSet as DisjointSet;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod huge;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub use huge::HugePageAllocator;
