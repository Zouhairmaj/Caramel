//! Names the targets that get the PC video chip backends (NVENC, VA-API) once, as
//! `cfg(caramel_pc_gpu)`: x86-64 Linux with glibc. The vendor drivers are glibc libraries
//! loaded at run time, which a static musl binary cannot do, and the ARM boards Caramel runs
//! on have no such chip. Keep in step with the target table in `Cargo.toml`.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(caramel_pc_gpu)");
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") == "linux"
        && var("CARGO_CFG_TARGET_ARCH") == "x86_64"
        && var("CARGO_CFG_TARGET_ENV") == "gnu"
    {
        println!("cargo::rustc-cfg=caramel_pc_gpu");
    }
}
