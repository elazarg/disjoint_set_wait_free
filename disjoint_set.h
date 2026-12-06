#ifndef DISJOINT_SET_H
#define DISJOINT_SET_H

#include <stdbool.h>
#include <stddef.h>
#include <stdatomic.h>

typedef struct disj_node {
    _Atomic(struct disj_node *) parent;  /* Managed by the implementation. */
} disj_node;

typedef disj_node *disj_elem;

/*
 * Initialize size singleton sets in caller-owned storage. For size == 0,
 * arena may be NULL. Publish the initialized nodes to other threads using
 * normal C11 synchronization. Use &arena[i] as the handle for element i.
 *
 * Operations may link nodes from different arenas. Copy handles freely and
 * keep initialized nodes alive at their original addresses. Before
 * reusing or freeing storage, retire all handles and links that could reach it
 * and wait for outstanding operations on those nodes to finish.
 */
void init_arena(disj_node *arena, size_t size);

/* Both operations require live, initialized handles and may shorten paths.
 * same_set returns membership at one instant during the call.
 * unite returns false for the call that joins two sets, true if already joined.
 * Membership persists for the lifetime of the sets.
 */
bool same_set(disj_elem u, disj_elem v);
bool unite(disj_elem u, disj_elem v);

#endif
