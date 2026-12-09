//! Times Direct Play of a whole file, without the network: `direct_bench <file> [runs]`.
//! The body is read to its end and thrown away, so the time is what the server spends
//! reading the file and handing its bytes over.

use std::time::Instant;

use axum::http::HeaderMap;
use caramel_streamer::stream_media_file;
use http_body_util::BodyExt;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: direct_bench <file> [runs]");
    let runs: usize = args.next().map_or(1, |n| n.parse().expect("runs"));
    for _ in 0..runs {
        let start = Instant::now();
        let response =
            stream_media_file(std::path::Path::new(&path), &HeaderMap::new(), false).await;
        let mut body = response.into_body();
        let mut bytes = 0u64;
        let mut chunks = 0u64;
        while let Some(frame) = body.frame().await {
            if let Ok(data) = frame.expect("frame").into_data() {
                bytes += data.len() as u64;
                chunks += 1;
            }
        }
        let secs = start.elapsed().as_secs_f64();
        println!(
            "{:.1} MiB in {chunks} chunks, {secs:.3} s ({:.0} MiB/s)",
            bytes as f64 / 1_048_576.0,
            bytes as f64 / 1_048_576.0 / secs
        );
    }
}
