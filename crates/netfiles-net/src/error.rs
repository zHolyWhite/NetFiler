use std::io;

use netfiles_identity::IdentityError;

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("cannot prepare the node key for TLS")]
    Identity(#[from] IdentityError),
    #[error("cannot create the node certificate")]
    Certificate(#[from] rcgen::Error),
    #[error("invalid TLS configuration")]
    Tls(#[from] rustls::Error),
    #[error("TLS configuration is not usable for QUIC")]
    QuicTls(#[from] quinn::crypto::rustls::NoInitialCipherSuite),
    #[error("cannot open UDP socket")]
    Socket(#[source] io::Error),
    #[error("cannot start connection")]
    Connect(#[from] quinn::ConnectError),
    #[error("connection failed")]
    Connection(#[from] quinn::ConnectionError),
    #[error("peer did not present a usable certificate")]
    MissingPeerCertificate,
}
