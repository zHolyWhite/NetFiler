use netfiles_identity::NodeKey;
use rcgen::{CertificateParams, KeyPair, PKCS_ED25519};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use crate::NetError;

const CERTIFICATE_NAME: &str = "netfiles";

pub struct TlsCredentials {
    certificate: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
}

impl TlsCredentials {
    pub fn from_node_key(node_key: &NodeKey) -> Result<Self, NetError> {
        let key = PrivatePkcs8KeyDer::from(node_key.to_pkcs8_der()?);
        let key_pair = KeyPair::from_pkcs8_der_and_sign_algo(&key, &PKCS_ED25519)?;
        let certificate = CertificateParams::new(vec![CERTIFICATE_NAME.to_owned()])?
            .self_signed(&key_pair)?
            .der()
            .clone();
        Ok(Self { certificate, key })
    }

    pub(crate) fn chain(&self) -> Vec<CertificateDer<'static>> {
        vec![self.certificate.clone()]
    }

    pub(crate) fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(self.key.clone_key())
    }
}
