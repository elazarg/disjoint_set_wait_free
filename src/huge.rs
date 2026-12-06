//! Linux x86-64 transparent huge page allocation.
use std::{
    alloc::{AllocError, Allocator, Layout, System},
    ffi::{c_int, c_void},
    ptr::NonNull,
};

const PAGE: usize = 2 << 20;
const MADV_HUGEPAGE: c_int = 14;
unsafe extern "C" {
    fn madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;
}

/// System allocator that requests Linux transparent huge pages for allocations
/// of at least 2 MiB. Applies the hint before the arena is initialized.
/// The kernel chooses the backing page size. Large allocations use at least
/// 2 MiB alignment, which can increase allocator overhead and fragmentation.
#[derive(Clone, Copy, Debug, Default)]
pub struct HugePageAllocator;

fn aligned(layout: Layout) -> Result<Layout, AllocError> {
    if layout.size() >= PAGE {
        layout.align_to(PAGE).map_err(|_| AllocError)
    } else {
        Ok(layout)
    }
}

// SAFETY: each successful allocation is owned by System, with the same
// deterministic alignment adjustment applied during allocation and free.
unsafe impl Allocator for HugePageAllocator {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        let memory = System.allocate(aligned(layout)?)?;
        let ptr = memory.cast::<u8>().as_ptr();
        if layout.size() >= PAGE {
            // SAFETY: the range consists of complete, aligned pages in our allocation.
            unsafe {
                madvise(ptr.cast(), layout.size() / PAGE * PAGE, MADV_HUGEPAGE);
            }
        }
        // Return exactly the requested size so every fitting deallocation
        // layout makes the same huge-page alignment decision.
        Ok(NonNull::slice_from_raw_parts(memory.cast(), layout.size()))
    }
    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        // SAFETY: the caller owns the allocation with this original layout.
        unsafe {
            System.deallocate(ptr, aligned(layout).unwrap());
        }
    }
}
