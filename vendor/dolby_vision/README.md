# dolby_vision 3.4.0, patched copy

Source of the [`dolby_vision`](https://crates.io/crates/dolby_vision) crate, version 3.4.0, by quietvoid (MIT, see `LICENSE`), as published on crates.io. The root `Cargo.toml` uses it in place of the registry crate through `[patch.crates-io]`.

Caramel parses Dolby Vision metadata from files it does not control, so this copy refuses damaged metadata instead of trusting it. Every change is marked `Caramel patch` in the source:

- `src/rpu/mod.rs` and every file of `src/rpu` that reads Exp-Golomb codes: `read_ue_bounded` / `read_se_bounded` replace the reader's `read_ue` / `read_se`. A code longer than any field of the format (more than 31 leading zero bits) is an error, so no value is kept that could not be written back with a few bytes.
- `src/rpu/rpu_data_mapping.rs`: the pivot count per component is checked against the maximum of the format before the pivot table is created, an unsupported interpolation mode is an error instead of a panic, and a curve whose pieces do not all use the same mapping method is refused (the writer cannot write it back).
- `src/rpu/extension_metadata/cmv29.rs`, `cmv40.rs`, `mod.rs`: the declared number of extension blocks only hints the first allocation (at most 32), the list grows as blocks are really parsed.
- `src/rpu/extension_metadata/blocks/reserved.rs`: a reserved block cannot be longer than the data left to read.
- `src/rpu/extension_metadata/blocks/level8.rs`, `level9.rs`, `level10.rs`, `blocks/mod.rs`: a block with a length its level does not define is an error instead of a panic.

Not copied: the benches, the examples, the C API configuration and the test assets of the upstream repository (the unit tests that read them do not run from here). The regression tests for the patches are in `crates/caramel-streamer/src/remux/dolby_vision.rs`.

## Updating

1. Download the new version from crates.io and replace `src/`, `LICENSE` and `CHANGELOG.md`.
2. Re-apply each `Caramel patch` that the new version still needs (`git diff` of this folder against the upstream source shows them), or delete this folder and the `[patch.crates-io]` entry if none is needed any more.
3. Run `cargo test -p caramel-streamer dolby_vision`.
