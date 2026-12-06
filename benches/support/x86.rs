//! x86-64 comparison kernel. Both indices are validated before entering asm.
//! Only the paired path walk is hand-written. Root validation and linking use
//! the same Rust atomics and return convention as the library.
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

pub struct AssemblySet(Vec<AtomicU32>);
impl AssemblySet {
    pub fn new(n: usize) -> Self {
        assert!(u32::try_from(n.saturating_sub(1)).is_ok());
        Self((0..n).map(|i| AtomicU32::new(i as u32)).collect())
    }

    pub fn same_set(&self, a: usize, b: usize) -> bool {
        self.operate::<false>(a, b)
    }
    pub fn unite(&self, a: usize, b: usize) -> bool {
        self.operate::<true>(a, b)
    }

    #[inline]
    fn operate<const MERGE: bool>(&self, mut a: usize, mut b: usize) -> bool {
        loop {
            let mut p = self.0[a].load(SeqCst) as usize;
            let mut q = self.0[b].load(SeqCst) as usize;
            if p == q {
                return true;
            }

            // SAFETY: initial IDs are checked, and stored parents are in range.
            // All accesses are aligned 32-bit atomics on x86-64. TSO's ordinary
            // loads and stores implement acquire and release here. All root
            // changes use locked CAS. Keep the compiler memory clobber.
            unsafe {
                std::arch::asm!(
                    "2:",
                    "mov {g:e}, [{base} + 4*{p}]", "mov {h:e}, [{base} + 4*{q}]",
                    "cmp {p:e}, {g:e}", "jne 3f",
                    "cmp {q:e}, {h:e}", "je 6f", "jmp 4f", // both roots or only q advanced
                    "3: mov [{base} + 4*{a}], {g:e}",
                    "cmp {q:e}, {h:e}", "je 5f",
                    "4: mov [{base} + 4*{b}], {h:e}",
                    "5: mov {a:e}, {p:e}", "mov {b:e}, {q:e}",
                    "mov {p:e}, {g:e}", "mov {q:e}, {h:e}",
                    "cmp {p:e}, {q:e}", "jne 2b",
                    "6:",
                    base = in(reg) self.0.as_ptr(),
                    a = inout(reg) a => _, b = inout(reg) b => _,
                    p = inout(reg) p, q = inout(reg) q,
                    g = out(reg) _, h = out(reg) _, options(nostack)
                );
            }
            if p == q {
                return true;
            }
            if MERGE {
                if (p as u32).wrapping_mul(0x9e3779b9) > (q as u32).wrapping_mul(0x9e3779b9) {
                    std::mem::swap(&mut p, &mut q);
                }
                if self.0[p]
                    .compare_exchange(p as u32, q as u32, SeqCst, SeqCst)
                    .is_ok()
                {
                    return false;
                }
            } else if self.0[p].load(SeqCst) == p as u32 {
                return false;
            }
            a = p;
            b = q;
        }
    }
}
