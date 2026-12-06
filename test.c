#include "disjoint_set.h"

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <threads.h>

#define CHECK(expr) do {                                                   \
    if (!(expr)) {                                                         \
        fprintf(stderr, "%s:%d: failed: %s\n", __FILE__, __LINE__, #expr); \
        exit(EXIT_FAILURE);                                                \
    }                                                                      \
} while (0)

/* Check every ordered pair after each operation, including cross-arena links.
 * Each label is the expected component of the corresponding handle.
 */
static void check_partition(disj_elem nodes[4], const int labels[4]) {
    for (size_t i = 0; i < 4; ++i)
        for (size_t j = 0; j < 4; ++j)
            CHECK(same_set(nodes[i], nodes[j]) == (labels[i] == labels[j]));
}

static void test_membership(void) {
    disj_node left[2], right[2];
    init_arena(NULL, 0);
    init_arena(left, 2);
    init_arena(right, 2);
    disj_elem nodes[] = {&left[1], &right[0], &right[1], &left[0]};

    check_partition(nodes, (int[]){0, 1, 2, 3});
    CHECK(unite(nodes[0], nodes[0]));
    CHECK(!unite(nodes[1], nodes[0]));
    check_partition(nodes, (int[]){0, 0, 2, 3});
    CHECK(unite(nodes[0], nodes[1]));
    CHECK(!unite(nodes[2], nodes[3]));
    check_partition(nodes, (int[]){0, 0, 2, 2});
    CHECK(!unite(nodes[3], nodes[0]));
    check_partition(nodes, (int[]){0, 0, 0, 0});
    CHECK(unite(nodes[1], nodes[2]));
}

static int compare_handles(const void *a, const void *b) {
    uintptr_t left = (uintptr_t)(void *)*(const disj_elem *)a;
    uintptr_t right = (uintptr_t)(void *)*(const disj_elem *)b;
    return (left > right) - (left < right);
}

static void test_deep_chain(void) {
    const size_t count = 1000000;
    disj_node *arena = malloc(count * sizeof(*arena));
    disj_elem *nodes = malloc(count * sizeof(*nodes));
    CHECK(arena && nodes);
    init_arena(arena, count);
    for (size_t i = 0; i < count; ++i)
        nodes[i] = &arena[i];
    qsort(nodes, count, sizeof(*nodes), compare_handles);

    for (size_t i = 1; i < count; ++i)
        CHECK(!unite(nodes[i - 1], nodes[i]));
    CHECK(atomic_load(&nodes[0]->parent) == nodes[1]);
    CHECK(same_set(nodes[0], nodes[count - 1]));
    CHECK(atomic_load(&nodes[0]->parent) == nodes[2]);
    CHECK(unite(nodes[count - 1], nodes[0]));
    free(nodes);
    free(arena);
}

enum { THREADS = 4, EDGES = 4096 };
struct worker {
    disj_node *nodes;
    atomic_int *ready;
    bool reverse;
};

static int merge_edges(void *arg) {
    struct worker *worker = arg;
    atomic_fetch_add(worker->ready, 1);
    while (atomic_load(worker->ready) < THREADS)
        thrd_yield();

    int merged = 0;
    for (size_t i = 0; i < EDGES; ++i) {
        disj_elem a = &worker->nodes[i], b = &worker->nodes[i + 1];
        if (!unite(worker->reverse ? b : a, worker->reverse ? a : b))
            ++merged;
        CHECK(same_set(a, b));
        CHECK(!same_set(a, &worker->nodes[EDGES + 1]));
    }
    return merged;
}

static void test_contention(void) {
    disj_node nodes[EDGES + 2];
    init_arena(nodes, EDGES + 2);
    atomic_int ready = ATOMIC_VAR_INIT(0);
    thrd_t threads[THREADS];
    struct worker workers[THREADS];
    for (size_t i = 0; i < THREADS; ++i) {
        workers[i] = (struct worker){nodes, &ready, i % 2 != 0};
        CHECK(thrd_create(&threads[i], merge_edges, &workers[i]) == thrd_success);
    }
    int total = 0;
    for (size_t i = 0; i < THREADS; ++i) {
        int merged;
        CHECK(thrd_join(threads[i], &merged) == thrd_success);
        total += merged;
    }
    CHECK(total == EDGES);
    CHECK(same_set(&nodes[0], &nodes[EDGES]));
}

int main(void) {
    test_membership();
    test_deep_chain();
    test_contention();
    puts("Membership, deep-chain splitting, and concurrent unions passed.");
    return EXIT_SUCCESS;
}
