//! Times the extraction of a whole ASS subtitle track: `ass_bench <file> [ordinal]`.

use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: ass_bench <file> [ordinal]");
    let ordinal: usize = args.next().map_or(0, |n| n.parse().expect("ordinal"));
    let start = Instant::now();
    let script = caramel_streamer::read_ass_subtitle_script(std::path::Path::new(&path), ordinal)
        .expect("read")
        .expect("an ASS track");
    println!(
        "{} bytes of script in {:.1} ms",
        script.len(),
        start.elapsed().as_secs_f64() * 1000.0
    );
}
