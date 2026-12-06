# Wait-Free Disjoint Set

A C11 union-find implementation for concurrent membership queries and merges.
It follows Algorithms 2 and 3 with one-try path splitting (Algorithm 4) from
the revised version of Siddhartha V. Jayanti and Robert E. Tarjan's PODC 2016
paper. The implementation includes the forest invariant, linearization points,
and termination arguments. [A Randomized Concurrent Algorithm for Disjoint Set Union](https://arxiv.org/abs/1612.01514)

## Usage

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

## Requirements and bounds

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

## Running the tests

The test suite uses C11 threads.

```sh
cc -std=c11 -Wall -Wextra -Wpedantic -pthread disjoint_set.c test.c -o test
./test
```
