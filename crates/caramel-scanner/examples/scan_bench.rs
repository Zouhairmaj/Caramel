//! Times a first scan and a second (nothing changed) scan of a folder of films:
//! `scan_bench <folder>`. The database is created in a temporary folder.

use caramel_core::LibraryKind;
use caramel_db::Database;
use caramel_scanner::scan_library;

#[tokio::main]
async fn main() {
    let root = std::env::args().nth(1).expect("usage: scan_bench <folder>");
    let dir = tempfile::tempdir().expect("temp dir");
    let url = format!("sqlite://{}", dir.path().join("bench.db").display());
    let db = Database::connect(&url).await.expect("database");
    let library = db
        .create_library("Bench", LibraryKind::Movies, &root)
        .await
        .expect("library");
    for round in ["first", "second"] {
        let report = scan_library(&db, &library).await.expect("scan");
        println!(
            "{round} scan: {} files, {} added, {} unchanged, {} errors, {} ms",
            report.scanned_files,
            report.added,
            report.skipped_unchanged,
            report.errors.len(),
            report.duration_ms
        );
    }
}
