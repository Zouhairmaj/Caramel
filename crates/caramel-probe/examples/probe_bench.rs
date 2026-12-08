//! Times `probe_file` on one file: `probe_bench <file> [runs]`. Run it under `strace -c`
//! to count the system calls one probe costs.

use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: probe_bench <file> [runs]");
    let runs: u32 = args.next().map_or(1, |n| n.parse().expect("runs"));
    let start = Instant::now();
    let mut tracks = 0;
    for _ in 0..runs {
        let probe = caramel_probe::probe_file(std::path::Path::new(&path)).expect("probe");
        tracks = probe.tracks.len();
    }
    println!(
        "{runs} probe(s), {tracks} tracks, {:.2} ms each",
        start.elapsed().as_secs_f64() * 1000.0 / f64::from(runs)
    );
}
