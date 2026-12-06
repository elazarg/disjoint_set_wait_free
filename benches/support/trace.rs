pub fn setting<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name).map_or(default, |s| {
        s.parse().unwrap_or_else(|_| panic!("invalid {name}"))
    })
}
pub type Op = (usize, usize, bool);

pub fn trace(workload: &str, n: usize, seed: u64) -> impl Iterator<Item = Op> {
    let mut state = seed;
    let mut next_id = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as usize % n
    };
    (0..4 * n).map(move |i| {
        let (a, b) = (next_id(), next_id());
        match workload {
            "90%-queries" => (a, b, i % 10 == 0),
            "hot" if i % 11 != 0 => (a % 1024, b % 1024, i % 2 == 0),
            "ordered" if i < n - 1 => (i, i + 1, true),
            "ordered" => (a, b, false),
            _ => (a, b, i % 2 == 0),
        }
    })
}
