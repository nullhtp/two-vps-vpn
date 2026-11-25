//! Domain rules shared by the command line, terminal UI and server operations.
pub mod devices;
pub mod hosts;
pub mod profile;
pub mod routing;

pub use devices::{batch_names, numbered_names, DeviceName};
pub use hosts::{Group, Hosts, Language, Role};

pub fn digest(bytes: impl AsRef<[u8]>) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes.as_ref()))
}

pub mod deployment;
pub mod keys;

pub mod compose;
