//! Ed25519 key and signatures of the Mac updates (CAR-19). Not part of the app.
//!
//! - `sign_update keygen <private-key-file>`: makes a new key pair, writes the private key
//!   (base64 PKCS#8, to keep secret: the `CARAMEL_UPDATE_SIGNING_KEY` secret of the release
//!   workflow) to the file, created with mode 600, and prints the public key (base64, the
//!   content of `packaging/macos/update-signing.pub`).
//! - `sign_update public <private-key-file>`: prints the public key of an existing key.
//! - `sign_update sign <file>`: signs the file with the key in `CARAMEL_UPDATE_SIGNING_KEY`,
//!   writes `<file>.sig`, then checks it with the public key built into Caramel, so a
//!   secret that does not match the built-in key fails the release instead of shipping
//!   updates nobody can install.

use std::io::Write as _;
use std::process::ExitCode;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use caramel_server::updates::{signature_is_valid, update_public_key};

fn keygen(path: &str) -> Result<(), String> {
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|e| e.to_string())?;
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path).map_err(|e| format!("{path}: {e}"))?;
    writeln!(file, "{}", STANDARD.encode(pkcs8.as_ref())).map_err(|e| e.to_string())?;
    println!("{}", STANDARD.encode(pair.public_key().as_ref()));
    Ok(())
}

fn public(path: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let pkcs8 = STANDARD
        .decode(text.trim())
        .map_err(|_| format!("{path} is not base64"))?;
    let pair =
        Ed25519KeyPair::from_pkcs8(&pkcs8).map_err(|_| format!("{path} is not an Ed25519 key"))?;
    println!("{}", STANDARD.encode(pair.public_key().as_ref()));
    Ok(())
}

fn sign(path: &str) -> Result<(), String> {
    let secret = std::env::var("CARAMEL_UPDATE_SIGNING_KEY")
        .map_err(|_| "CARAMEL_UPDATE_SIGNING_KEY is not set".to_owned())?;
    let pkcs8 = STANDARD
        .decode(secret.trim())
        .map_err(|_| "CARAMEL_UPDATE_SIGNING_KEY is not base64".to_owned())?;
    let pair = Ed25519KeyPair::from_pkcs8(&pkcs8)
        .map_err(|_| "CARAMEL_UPDATE_SIGNING_KEY is not an Ed25519 key".to_owned())?;
    let message = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let signature = STANDARD.encode(pair.sign(&message).as_ref());
    let public = update_public_key()
        .ok_or_else(|| "packaging/macos/update-signing.pub is empty".to_owned())?;
    if !signature_is_valid(&public, &message, &signature) {
        return Err("the signing key does not match update-signing.pub".to_owned());
    }
    std::fs::write(format!("{path}.sig"), format!("{signature}\n"))
        .map_err(|e| format!("{path}.sig: {e}"))?;
    println!("signed {path}");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["keygen", path] => keygen(path),
        ["public", path] => public(path),
        ["sign", path] => sign(path),
        _ => Err(
            "usage: sign_update keygen <private-key-file> | public <private-key-file> | sign <file>"
                .to_owned(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("sign_update: {err}");
            ExitCode::FAILURE
        }
    }
}
