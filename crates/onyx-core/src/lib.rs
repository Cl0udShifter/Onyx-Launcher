pub mod auth;
pub mod content;
pub mod error;
pub mod instance;
pub mod java;
pub mod launch;
pub mod meta;
pub mod net;
pub mod storage;

pub use error::{CoreError, CoreResult};

pub fn core_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_crate_version() {
        assert_eq!(core_version(), "0.1.0");
    }
}
