/*
 * C implementation by Elazar Gershuni. Based on Jayanti and Tarjan,
 * "A Randomized Concurrent Algorithm for Disjoint Set Union" (PODC 2016).
 * Algorithm numbers refer to the revised paper, https://arxiv.org/abs/1612.01514.
 */
#include "disjoint_set.h"

#include <stdint.h>

_Static_assert(ATOMIC_POINTER_LOCK_FREE == 2, "requires always-lock-free pointer atomics");

/*
 * Use the default sequentially consistent atomics so all observations and CAS
 * operations admit the interleaving used in the paper's Section 3 proof.
 * Order live nodes by their stable uintptr_t encodings (see README).
 * Initially every node is a root. A link attaches a root to a strictly larger
 * node. In the forest of these original links, a split only replaces a parent
 * with a proper ancestor. Thus every non-self edge increases, cycles are
 * impossible, and a node that loses root status can never regain it.
 */
void init_arena(disj_node *arena, size_t size) {
    for (size_t i = 0; i < size; ++i) {
        atomic_init(&arena[i].parent, &arena[i]);
    }
}

/* Algorithm 4, one-try splitting. Each observed parent stays in the input's
 * set even if another thread changes the edge. Reading parent->parent equal
 * to parent therefore witnesses the input's root at that instant.
 */
static disj_elem find_root(disj_elem u) {
    for (;;) {
        disj_elem parent = atomic_load(&u->parent);
        disj_elem grandparent = atomic_load(&parent->parent);
        if (parent == grandparent)
            return parent;

        /* On success the old edge still leads to parent, and grandparent is
         * above parent in the original link forest. On failure C overwrites
         * expected. Advance to the parent actually observed in either case.
         * If parent == u, u lost root status between our two loads, so the
         * next iteration must advance or return. All other steps move up.
         */
        disj_elem expected = parent;
        atomic_compare_exchange_strong(&u->parent, &expected, grandparent);
        u = parent;
    }
}

/* Algorithm 2. Linearize a completed query at the root observation in the
 * final find_root(v). Equal roots witness membership because sets only merge.
 * If the later self-parent check succeeds, u was still a distinct root at
 * that observation. On failure u has lost root status and the next find moves
 * strictly above it. A finite forest bounds these retries.
 */
bool same_set(disj_elem u, disj_elem v) {
    for (;;) {
        u = find_root(u);
        v = find_root(v);
        if (u == v)
            return true;
        if (atomic_load(&u->parent) == u)
            return false;
    }
}

/* Algorithm 3. Equal roots linearize at the second find's root observation.
 * A successful CAS linearizes a merge. At that instant u is a root and v is larger.
 * A member of u's tree can only reach u along increasing edges, hence v
 * belongs to another tree even if it has acquired a new parent since find.
 * Strong CAS failure proves u has permanently lost root status. Each retry
 * can be charged to a distinct retired root, so each call finishes in a
 * bounded number of its own steps given bounded-time atomic primitives.
 */
bool unite(disj_elem u, disj_elem v) {
    for (;;) {
        u = find_root(u);
        v = find_root(v);
        if (u == v)
            return true;

        if ((uintptr_t)(void *)v < (uintptr_t)(void *)u) {
            disj_elem tmp = u;
            u = v;
            v = tmp;
        }
        disj_elem expected = u;
        if (atomic_compare_exchange_strong(&u->parent, &expected, v))
            return false;
    }
}
