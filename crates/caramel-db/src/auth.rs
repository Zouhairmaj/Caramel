//! Argon2id password hashing and verification.

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use caramel_core::{CaramelError, CaramelResult};

/// Hash a plaintext password using Argon2id (v19) with a random cryptographic salt.
pub fn hash_password(password: &str) -> CaramelResult<String> {
    if password.is_empty() {
        return Err(CaramelError::Validation(
            "password must not be empty".to_owned(),
        ));
    }

    let hash = Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|err| CaramelError::Auth(format!("failed to hash password: {err}")))?;

    Ok(hash.to_string())
}

/// Verify a plaintext password against a PHC-formatted Argon2id hash string.
///
/// Returns `Ok(true)` if the password matches, `Ok(false)` if it does not match,
/// or `Err(CaramelError::Auth)` if the stored hash string is malformed.
pub fn verify_password(password: &str, password_hash: &str) -> CaramelResult<bool> {
    let parsed_hash = PasswordHash::new(password_hash)
        .map_err(|err| CaramelError::Auth(format!("invalid password hash format: {err}")))?;

    match Argon2::default().verify_password(password.as_bytes(), &parsed_hash) {
        Ok(()) => Ok(true),
        Err(argon2::password_hash::Error::PasswordInvalid) => Ok(false),
        Err(err) => Err(CaramelError::Auth(format!(
            "password verification failed: {err}"
        ))),
    }
}
