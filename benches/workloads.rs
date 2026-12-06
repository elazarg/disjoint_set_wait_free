#[cfg(target_arch = "x86_64")]
#[path = "support/x86.rs"]
mod x86;
use disjoint_set_wait_free::{DisjointSet, PointerDisjointSet};
use petgraph::unionfind::UnionFind;
use std::{hint::black_box, thread, time::Instant};
use uf_rush::UFRush;

#[path = "support/trace.rs"]
mod input;
use input::{Op, setting, trace};

fn run(ops: &[Op], mut f: impl FnMut(usize, usize, bool) -> bool) -> usize {
    let (mut merges, mut connected) = (0, 0);
    for &(a, b, merge) in ops {
        let yes = usize::from(f(a, b, merge));
        if merge {
            merges += yes
        } else {
            connected += yes
        }
    }
    black_box(connected);
    merges
}

fn parallel(ops: &[Op], threads: usize, f: impl Fn(usize, usize, bool) -> bool + Sync) -> usize {
    if threads == 1 {
        return run(ops, f);
    }
    thread::scope(|scope| {
        let workers: Vec<_> = ops
            .chunks(ops.len().div_ceil(threads))
            .map(|chunk| scope.spawn(|| run(chunk, &f)))
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).sum()
    })
}

fn measure(f: impl FnOnce() -> usize) -> (f64, usize) {
    let start = Instant::now();
    let merges = f();
    (start.elapsed().as_secs_f64() * 1000.0, merges)
}

fn main() {
    let n = setting("DSU_NODES", 1usize << 18);
    let seed = setting("DSU_SEED", 0x456789abcdef_u64);
    let repetitions = setting("DSU_REPEATS", 7usize);
    let counts = std::env::var("DSU_THREADS").unwrap_or_else(|_| "1,4".into());
    let counts: Vec<usize> = counts
        .split(',')
        .map(|v| v.parse().expect("invalid worker count"))
        .collect();
    assert!(n > 0 && u32::try_from(n).is_ok() && repetitions > 0 && seed != 0);
    assert!(counts.iter().all(|&t| t > 0) && repetitions % 2 == 1);
    let workloads = ["mixed", "90%-queries", "hot", "ordered"];
    let selected = std::env::var("DSU_WORKLOAD").ok();
    assert!(
        selected.as_deref().is_none_or(|w| workloads.contains(&w)),
        "unknown workload"
    );
    println!("workload threads implementation median_ms");
    for workload in workloads {
        if selected.as_deref().is_some_and(|w| w != workload) {
            continue;
        }
        let ops: Vec<_> = trace(workload, n, seed).collect();
        let mut reference = UnionFind::<u32>::new(n);
        let expected = run(&ops, |a, b, merge| {
            if merge {
                reference.union(a as u32, b as u32)
            } else {
                reference.equiv(a as u32, b as u32)
            }
        });
        for &threads in &counts {
            let mut names = vec!["pointer", "compact", "uf_rush"];
            #[cfg(target_arch = "x86_64")]
            names.push("x86-asm");
            if threads == 1 {
                names.push("petgraph")
            }
            let entries = names.len();
            let mut samples = vec![Vec::new(); entries];
            for round in 0..=repetitions {
                for j in 0..entries {
                    let k = (j + round) % entries;
                    let (ms, merges) = match names[k] {
                        "pointer" => {
                            let sets = PointerDisjointSet::new(n);
                            measure(|| {
                                parallel(&ops, threads, |a, b, m| {
                                    if m {
                                        !sets.unite(a, b)
                                    } else {
                                        sets.same_set(a, b)
                                    }
                                })
                            })
                        }
                        "compact" => {
                            let sets = DisjointSet::new(n);
                            measure(|| {
                                parallel(&ops, threads, |a, b, m| {
                                    if m {
                                        !sets.unite(a, b)
                                    } else {
                                        sets.same_set(a, b)
                                    }
                                })
                            })
                        }
                        #[cfg(target_arch = "x86_64")]
                        "x86-asm" => {
                            let sets = x86::AssemblySet::new(n);
                            measure(|| {
                                parallel(&ops, threads, |a, b, m| {
                                    if m {
                                        !sets.unite(a, b)
                                    } else {
                                        sets.same_set(a, b)
                                    }
                                })
                            })
                        }
                        "uf_rush" => {
                            let sets = UFRush::new(n);
                            measure(|| {
                                parallel(&ops, threads, |a, b, m| {
                                    if m { sets.unite(a, b) } else { sets.same(a, b) }
                                })
                            })
                        }
                        _ => {
                            let mut sets = UnionFind::<u32>::new(n);
                            measure(|| {
                                run(&ops, |a, b, m| {
                                    if m {
                                        sets.union(a as u32, b as u32)
                                    } else {
                                        sets.equiv(a as u32, b as u32)
                                    }
                                })
                            })
                        }
                    };
                    assert_eq!(merges, expected);
                    if round > 0 {
                        samples[k].push(ms);
                    }
                }
            }
            for (mut times, name) in samples.into_iter().zip(names) {
                times.sort_by(f64::total_cmp);
                println!("{workload} {threads} {name} {:.1}", times[repetitions / 2]);
            }
        }
    }
}
