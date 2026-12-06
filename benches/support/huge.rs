use disjoint_set_wait_free::HugePageAllocator;
use std::{
    alloc::{AllocError, Allocator, Layout},
    ptr::NonNull,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

/// Record the arena address to look up its backing after initialization.
#[derive(Default)]
pub struct Huge(AtomicUsize);

// SAFETY: both allocation and deallocation delegate to the same allocator.
unsafe impl Allocator for Huge {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        let memory = HugePageAllocator.allocate(layout)?;
        self.0.store(memory.cast::<u8>().as_ptr().addr(), Relaxed);
        Ok(memory)
    }
    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        unsafe { HugePageAllocator.deallocate(ptr, layout) }
    }
}

impl Huge {
    pub fn backing(&self) -> String {
        let addr = self.0.load(Relaxed);
        let Ok(maps) = std::fs::read_to_string("/proc/self/smaps") else {
            return "smaps unavailable".into();
        };
        let mut matched = false;
        for line in maps.lines() {
            if let Some((lo, hi)) = line
                .split_whitespace()
                .next()
                .and_then(|s| s.split_once('-'))
            {
                matched = usize::from_str_radix(lo, 16)
                    .ok()
                    .zip(usize::from_str_radix(hi, 16).ok())
                    .is_some_and(|(a, b)| (a..b).contains(&addr));
            } else if matched && line.starts_with("AnonHugePages:") {
                return line.to_owned();
            }
        }
        "no mapping found".into()
    }
}
