#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "support/huge.rs"]
mod huge;
#[path = "support/trace.rs"]
mod input;

use disjoint_set_wait_free::{DisjointSet, Operation};
use input::{setting, trace};
use petgraph::unionfind::UnionFind;
use std::{alloc::Allocator, hint::black_box, thread, time::Instant};

fn measure<A: Allocator + Sync>(
    d: &DisjointSet<A>,
    threads: usize,
    batch: bool,
    ops: &[Operation],
    out: &mut [bool],
) -> f64 {
    let run = |ops: &[Operation], out: &mut [bool]| {
        if batch {
            d.apply_batch(ops, out);
        } else {
            for (&op, r) in ops.iter().zip(out) {
                *r = match op {
                    Operation::SameSet(a, b) => d.same_set(a as usize, b as usize),
                    Operation::Unite(a, b) => d.unite(a as usize, b as usize),
                };
            }
        }
    };
    let start = Instant::now();
    if threads == 1 {
        run(ops, out)
    } else {
        let chunk = ops.len().div_ceil(threads);
        thread::scope(|scope| {
            for (ops, out) in ops.chunks(chunk).zip(out.chunks_mut(chunk)) {
                scope.spawn(|| run(ops, out));
            }
        });
    }
    start.elapsed().as_secs_f64() * 1000.0
}

fn main() {
    let n = setting("DSU_NODES", 1usize << 22);
    let threads = setting("DSU_THREADS", 4usize);
    let seed = setting("DSU_SEED", 22691u64);
    let reps = setting("DSU_REPEATS", 7usize);
    assert!(
        n > 0 && n <= u32::MAX as usize && threads > 0 && seed != 0 && reps > 0 && reps % 2 == 1
    );
    let selected = std::env::var("DSU_WORKLOAD").ok();
    let workloads = ["mixed", "90%-queries", "hot", "ordered"];
    assert!(selected.as_deref().is_none_or(|w| workloads.contains(&w)));
    let cases: &[(&str, bool, bool)] = match std::env::var_os("DSU_COMPARE_THP") {
        None => &[("scalar", false, false), ("batch", true, false)],
        Some(_) if cfg!(all(target_os = "linux", target_arch = "x86_64")) => &[
            ("scalar", false, false),
            ("batch", true, false),
            ("scalar-thp", false, true),
            ("batch-thp", true, true),
        ],
        _ => panic!("THP experiment requires x86-64 Linux"),
    };
    println!("nodes={n} threads={threads} seed={seed} repeats={reps}");
    for workload in workloads
        .into_iter()
        .filter(|&w| selected.as_deref().is_none_or(|s| s == w))
    {
        let ops: Vec<_> = trace(workload, n, seed)
            .map(|(a, b, m)| {
                if m {
                    Operation::Unite(a as u32, b as u32)
                } else {
                    Operation::SameSet(a as u32, b as u32)
                }
            })
            .collect();
        let mut model = UnionFind::<u32>::new(n);
        let expected: Vec<_> = ops
            .iter()
            .map(|&o| match o {
                Operation::Unite(a, b) => !model.union(a, b),
                Operation::SameSet(a, b) => model.equiv(a, b),
            })
            .collect();
        let count_merges = |out: &[bool]| {
            ops.iter()
                .zip(out)
                .filter(|(o, r)| matches!(o, Operation::Unite(..)) && !**r)
                .count()
        };
        let merges = count_merges(&expected);
        let mut out = vec![true; ops.len()];
        let mut samples = vec![Vec::new(); cases.len()];
        for round in 0..=reps {
            for j in 0..cases.len() {
                let k = (round + j) % cases.len();
                let (_, batch, thp) = cases[k];
                let ms = if thp {
                    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
                    {
                        let alloc = huge::Huge::default();
                        let d = DisjointSet::new_in(n, &alloc);
                        if round == 0 {
                            println!("{} {}", cases[k].0, alloc.backing());
                        }
                        measure(&d, threads, batch, &ops, &mut out)
                    }
                    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
                    unreachable!()
                } else {
                    measure(&DisjointSet::new(n), threads, batch, &ops, &mut out)
                };
                black_box(&out);
                if threads == 1 {
                    assert_eq!(out, expected)
                } else {
                    assert_eq!(count_merges(&out), merges)
                }
                if round > 0 {
                    samples[k].push(ms);
                }
            }
        }
        for ((name, _, _), mut times) in cases.iter().zip(samples) {
            times.sort_by(f64::total_cmp);
            println!(
                "{workload} {name} {:.3} ms [p25 {:.3}, p75 {:.3}]",
                times[reps / 2],
                times[reps / 4],
                times[3 * reps / 4]
            );
        }
    }
}
