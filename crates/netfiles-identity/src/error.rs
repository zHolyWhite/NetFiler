use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("cannot read node key at {path}")]
    ReadKey { path: PathBuf, source: io::Error },
    #[error("cannot write node key at {path}")]
    WriteKey { path: PathBuf, source: io::Error },
    #[error("node key at {path} has {actual} bytes, expected {expected}")]
    MalformedKey {
        path: PathBuf,
        actual: usize,
        expected: usize,
    },
    #[error("system random number generator failed: {0}")]
    Entropy(getrandom::Error),
    #[error("cannot encode node key as PKCS#8: {0}")]
    Pkcs8(ed25519_dalek::pkcs8::Error),
}
