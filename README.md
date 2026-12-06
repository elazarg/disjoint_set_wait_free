# Wait-Free Disjoint Set

Fast, wait-free concurrent union-find (disjoint set) for Rust and C11.
The default Rust implementation uses **four bytes per element** on targets
with 32-bit atomics. Union and connectivity queries are linearizable and
allocate no memory.

- **467 million operations per second** on a mixed trace using Rust batches,
  transparent huge pages, and 11 workers on an Intel Core Ultra 7 155U.
  [Batch benchmarks](#batch-throughput)
- **6.7 ms for 1,048,576 mixed online calls** with four workers on the same CPU,
  compared with 6.8 ms for the hand-written x86-64 traversal and 12.5 ms for
  `uf_rush` 0.2.1. [Online benchmarks](#online-operations)

The pointer implementations follow Algorithms 2 and 3 with one-try path splitting (Algorithm 4) from
the revised version of Siddhartha V. Jayanti and Robert E. Tarjan's PODC 2016
paper. The implementation includes the forest invariant, linearization points,
and termination arguments. [A Randomized Concurrent Algorithm for Disjoint Set Union](https://arxiv.org/abs/1612.01514)

## Rust

The `disjoint-set-wait-free` crate requires Rust 1.100 or newer and has no
runtime dependencies. Each instance owns a fixed arena. Its integer IDs range from zero to one less than its size.
Rustup selects Rust 1.100.1 when you run Cargo commands from this checkout.

```rust
use disjoint_set_wait_free::DisjointSet;

let sets = DisjointSet::new(3);
assert!(!sets.unite(0, 1)); // this call merged the sets
std::thread::scope(|s| {
    s.spawn(|| assert!(sets.same_set(1, 0)));
    s.spawn(|| assert!(!sets.unite(1, 2)));
});
assert!(sets.same_set(0, 2));
```

On targets with 32-bit atomics, `DisjointSet` uses four bytes per element,
supports IDs through `u32::MAX`, and traverses both parent paths together.
`CompactDisjointSet` is an alias for this type. Only a root link requires
compare-exchange. A release store can shorten a path
because its target remains an ancestor even if another thread has already
linked the node to a farther ancestor. The finite-population wait-free argument assumes
bounded-step atomic loads, stores and strong compare-exchange. See the proof
beside the operations in [compact.rs](src/compact.rs).

Where 32-bit atomics are available, `apply_batch` writes one boolean per
operation in input order. Each operation has the same
linearization points and return value as its scalar counterpart. Other threads
can interleave. The batch uses caller-owned slices and constant auxiliary
space.

```rust
use disjoint_set_wait_free::{DisjointSet, Operation::{SameSet, Unite}};

let sets = DisjointSet::new(100);
let mut results = [false; 3];
sets.apply_batch(&[SameSet(3, 7), Unite(3, 7), SameSet(3, 7)], &mut results);
assert_eq!(results, [false, false, true]);
```

On x86-64, the batch loop prefetches future parent slots once the arena reaches
4 MiB. For 16 MiB or larger arenas and batches of at least 512 operations, it
also tries a second parent link when 8–24 of the first 32 operations are unions.
These thresholds were tuned on the machine below. All hints are bounds-checked.
An invalid ID panics when its turn arrives, preserving earlier results.

On x86-64 Linux, `DisjointSet::new_in(n, HugePageAllocator)` requests
transparent huge pages before initializing the arena. This also works with
individual `unite` and `same_set` calls. The allocator aligns allocations of
at least 2 MiB to a huge-page boundary, which can cost additional address space.
Linux decides which pages get promoted. [Linux transparent huge page documentation](https://docs.kernel.org/admin-guide/mm/transhuge.html)

Both types accept a custom allocator via `new_in(len, allocator)`. Queries and
unions operate through a shared reference and allocate no memory. Use
`PointerDisjointSet` for pointer-sized IDs. It also provides the default on
targets with pointer atomics but without 32-bit atomics. The pointer
implementation stores one atomic pointer per element and orders nodes by an
odd multiple of their addresses. The compact version uses an odd multiple of
the element ID. These deterministic orders give distinct priorities and
disperse adjacent nodes. An adversarial union sequence can still build a chain.

`cargo test` runs the Rust tests. `cargo bench --bench workloads` compares
both Rust types, a hand-written traversal on x86-64, `uf_rush`, and
single-threaded `petgraph`. By default the benchmark uses 262,144
nodes, excludes construction, and reports the median of seven runs following
a warm-up. It covers uniform mixed operations, mostly queries, contention on
1,024 hot IDs, and unions between adjacent IDs.

## Benchmarks

These measurements ran on an Intel Core Ultra 7 155U. Lower times are better.
The repository includes the [online benchmark](benches/workloads.rs) and
[batch benchmark](benches/batch.rs).

### Online operations

Each cell gives median milliseconds for 1,048,576 online calls. Four workers
shared the CPU affinity mask 4–7 (four E-cores). The runs used Rust 1.100.1,
native CPU code generation, fat LTO, one codegen unit, and nine measured
repetitions per implementation. The workers process contiguous chunks, so the
ordered workload overlaps one worker's adjacent unions with other workers' queries.
Timing includes worker launch and join and excludes trace and arena construction.

| Workload | Compact Rust | Pointer Rust | x86-64 assembly | uf_rush 0.2.1 |
| --- | ---: | ---: | ---: | ---: |
| Uniform, half queries | 6.7 | 7.1 | 6.8 | 12.5 |
| Uniform, 90% queries | 2.6 | 4.1 | 2.6 | 7.9 |
| Hot IDs | 2.1 | 2.3 | 2.2 | 11.5 |
| Ordered unions | 2.7 | 3.7 | 2.9 | 6.2 |

On a second uniform mixed trace with 4,194,304 nodes and 16,777,216 calls,
the respective medians were 208.8, 320.8, 211.7, and 734.2 ms. Core placement
matters on this hybrid CPU. With four workers on CPUs 0, 2, 4, and 5 the
pointer version took 9.2 ms and the compact version 9.5 ms on the smaller
mixed trace. For one worker on CPU 0, sequential `petgraph` won the ordered
trace at 5.0 ms, versus 5.7 ms for compact Rust.

Across worker counts from 1 to 14, the lowest measured median for the small
mixed trace was 4.3 ms with ten workers on CPUs 0, 2, and 4–11. That is about
244 million calls per second. This sweep used seven measured runs for the
ten-worker result.

In a separate four-E-core comparison, compact Rust took 6.5 ms on the small
mixed workload, the C library called from Rust took 9.8 ms, and Wenzel Jakob's
rank-packed C++ implementation took 10.2 ms. The C++ harness inlined the
operations into a native loop per worker, checked input bounds, and adapted
the union return value to report whether that call merged the sets.
[C++ source revision](https://github.com/wjakob/dset/blob/7967ef0e6041cd9d73b9c7f614ab8ae92e9e587a/dset.h)

To reproduce the four-E-core runs on this machine, use these commands.

```sh
export RUSTFLAGS="-C target-cpu=native" CARGO_PROFILE_BENCH_LTO=fat CARGO_PROFILE_BENCH_CODEGEN_UNITS=1
DSU_THREADS=4 DSU_REPEATS=9 DSU_SEED=270220039 taskset -c 4-7 cargo bench --locked --bench workloads
DSU_THREADS=4 DSU_REPEATS=5 DSU_SEED=839402601 DSU_NODES=4194304 DSU_WORKLOAD=mixed taskset -c 4-7 cargo bench --locked --bench workloads
```

### Batch throughput

Each row uses 16,777,216 operations on 4,194,304 elements with four workers on
CPUs 4–7. The scalar loop and `apply_batch` consume identical input slices and
write a boolean for every operation. Times are median milliseconds from seven
measured runs with seed 746921, following one warm-up. They include worker
launch and join. Trace generation, arena construction, and checking output
are outside the timer. The 16 MiB arena showed 16 MiB of `AnonHugePages` in
the huge-page warm-ups.

| Workload | Scalar | Batch | Scalar, huge pages | Batch, huge pages |
|---|---:|---:|---:|---:|
| Uniform, 50% queries | 133.8 | 92.2 | 127.8 | 88.2 |
| Uniform, 90% queries | 124.4 | 95.1 | 119.3 | 90.8 |
| Hot IDs | 72.8 | 27.9 | 70.9 | 26.9 |
| Adjacent unions then queries | 110.4 | 79.5 | 108.5 | 77.1 |

With seed 22691 the four-worker mixed trace took 137.0 ms for scalar calls
and 88.5 ms for a batch on huge pages. The benchmark checks every result
against `petgraph` with one worker. With multiple workers the sequence of
individual results depends on the schedule, so it checks the total number of
successful merges.

The lowest mixed-trace median in the affinity sweep for seed 746921 was
37.0 ms (453 million operations/s) with 11 workers on CPUs 0–2 and 4–11,
compared with 53.8 ms for scalar calls on those CPUs. Seven measured runs gave
an interquartile range of 36.7–40.1 ms for the batch with huge pages.
Repeating that placement for 15 measured runs gave 35.9 ms (467 million
operations/s, interquartile range 35.7–36.1 ms), versus 51.1 ms for scalar
calls. Using all 14 logical CPUs took 59.6 ms in the sweep. Each worker owns
an equal-sized input chunk. With four workers, profile-guided compilation
trained on all four workloads at seed 314159 gave 92.3 ms on the held-out
mixed trace, compared with 88.2 ms using the native build above.

```sh
export RUSTFLAGS="-C target-cpu=native" CARGO_PROFILE_BENCH_LTO=fat CARGO_PROFILE_BENCH_CODEGEN_UNITS=1
DSU_COMPARE_THP=1 DSU_SEED=746921 DSU_THREADS=4 taskset -c 4-7 cargo bench --locked --bench batch
DSU_COMPARE_THP=1 DSU_SEED=746921 DSU_THREADS=11 DSU_WORKLOAD=mixed DSU_REPEATS=15 taskset -c 0-2,4-11 cargo bench --locked --bench batch
```

## C usage

```c
#include "disjoint_set.h"

void example(void) {
    disj_node arena[3];
    init_arena(arena, 3);
    disj_elem first = &arena[0];
    disj_elem second = &arena[1];

    unite(first, second);     /* false: this call joined the sets */
    unite(second, first);     /* true: they were already joined */
    same_set(first, second);  /* true */
}
```

For callers of the earlier API, change arena declarations from `disj_elem[]`
to `disj_node[]` and obtain handles with `&arena[i]`. Caller-owned handles
remain valid across merges. Initialize nodes before publishing them to worker
threads. Keep their addresses stable. Cross-arena merges are supported, so
reclaim linked storage only after all accesses through either set have ended
and the affected handles have been retired.

## C requirements and bounds

The target must provide C11 atomics, always-lock-free atomic pointers, and
`uintptr_t` with a stable, distinct integer encoding for each live node's
`void *` address. Integer comparison supplies a total order across allocations.
Strong pointer compare-exchange must match equal node addresses, including
copies of a handle. All parent accesses during operations use sequential consistency.

Wait-freedom assumes a finite node population during an operation and a bounded
number of the executing thread's own steps for each atomic pointer load and
strong compare-exchange, including under contention. The build checks the
always-lock-free property. The stronger per-operation bound depends on the
target's atomic implementation. Both public operations use constant stack space.

Correctness holds for any fixed node order. The paper's expected work bound
for one-try splitting (Theorem 5.2) assumes a random node order independent of
the linearization order of unions. This implementation orders nodes by address.
For workloads that need the randomized analysis, assign logical elements to
slots by an independent uniform random permutation and satisfy the paper's
scheduling assumption. Ordered merges can otherwise build a linear chain.

## Running the C tests

The test suite uses C11 threads.

```sh
cc -std=c11 -Wall -Wextra -Wpedantic -pthread disjoint_set.c test.c -o test
./test
```

## Continuous integration

GitHub Actions runs Rust and C tests on Linux x86-64 and Arm64. It checks
Rust 1.100.0 on x86-64, runs the Rust test suite under Miri, verifies the
crate package, and smoke-tests both benchmark harnesses. The benchmark tables
above come from runs on the specified hardware.
