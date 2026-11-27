use netfiles_identity::NodeId;
use rustls::pki_types::CertificateDer;
use rustls::{CertificateError, Error};
use webpki::EndEntityCert;

const ED25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

pub fn node_id_of(certificate: &CertificateDer<'_>) -> Result<NodeId, Error> {
    let parsed = EndEntityCert::try_from(certificate)
        .map_err(|_| Error::InvalidCertificate(CertificateError::BadEncoding))?;
    let spki = parsed.subject_public_key_info();
    let public_key = spki
        .strip_prefix(&ED25519_SPKI_PREFIX)
        .and_then(|key| <&[u8; 32]>::try_from(key).ok())
        .ok_or(Error::InvalidCertificate(
            CertificateError::ApplicationVerificationFailure,
        ))?;
    Ok(NodeId::from_public_key(public_key))
}
