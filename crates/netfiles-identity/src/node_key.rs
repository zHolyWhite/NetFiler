use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

use ed25519_dalek::pkcs8::EncodePrivateKey;
use ed25519_dalek::{SECRET_KEY_LENGTH, SecretKey, SigningKey};

use crate::{IdentityError, NodeId};

pub struct NodeKey(SigningKey);

impl NodeKey {
    pub fn load_or_create(path: &Path) -> Result<Self, IdentityError> {
        match File::open(path) {
            Ok(file) => Self::read_from(file, path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::create(path),
            Err(source) => Err(IdentityError::ReadKey {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    pub fn node_id(&self) -> NodeId {
        NodeId::from_public_key(self.0.verifying_key().as_bytes())
    }

    pub fn to_pkcs8_der(&self) -> Result<Vec<u8>, IdentityError> {
        let document = self.0.to_pkcs8_der().map_err(IdentityError::Pkcs8)?;
        Ok(document.as_bytes().to_vec())
    }

    fn read_from(mut file: File, path: &Path) -> Result<Self, IdentityError> {
        let mut contents = Vec::with_capacity(SECRET_KEY_LENGTH);
        file.read_to_end(&mut contents)
            .map_err(|source| IdentityError::ReadKey {
                path: path.to_path_buf(),
                source,
            })?;
        let secret =
            SecretKey::try_from(contents.as_slice()).map_err(|_| IdentityError::MalformedKey {
                path: path.to_path_buf(),
                actual: contents.len(),
                expected: SECRET_KEY_LENGTH,
            })?;
        Ok(Self(SigningKey::from_bytes(&secret)))
    }

    fn create(path: &Path) -> Result<Self, IdentityError> {
        let mut secret: SecretKey = [0; SECRET_KEY_LENGTH];
        getrandom::fill(&mut secret).map_err(IdentityError::Entropy)?;
        write_new_private_file(path, &secret).map_err(|source| IdentityError::WriteKey {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(Self(SigningKey::from_bytes(&secret)))
    }
}

fn write_new_private_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = private_create_options().open(path)?;
    file.write_all(contents)?;
    file.sync_all()
}

#[cfg(unix)]
fn private_create_options() -> OpenOptions {
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    options
}

#[cfg(not(unix))]
fn private_create_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    options
}

#[cfg(test)]
mod tests {
    use super::NodeKey;
    use crate::IdentityError;

    #[test]
    fn creates_key_once_and_loads_the_same_identity() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("node.key");
        let created = NodeKey::load_or_create(&path).unwrap();
        let loaded = NodeKey::load_or_create(&path).unwrap();
        assert_eq!(created.node_id(), loaded.node_id());
        assert_eq!(std::fs::read(&path).unwrap().len(), 32);
    }

    #[test]
    fn different_keys_have_different_ids() {
        let dir = tempfile::tempdir().unwrap();
        let first = NodeKey::load_or_create(&dir.path().join("a.key")).unwrap();
        let second = NodeKey::load_or_create(&dir.path().join("b.key")).unwrap();
        assert_ne!(first.node_id(), second.node_id());
    }

    #[test]
    fn rejects_key_file_with_wrong_length_without_touching_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node.key");
        std::fs::write(&path, [7; 31]).unwrap();
        let result = NodeKey::load_or_create(&path);
        assert!(matches!(
            result,
            Err(IdentityError::MalformedKey { actual: 31, .. })
        ));
        assert_eq!(std::fs::read(&path).unwrap(), [7; 31]);
    }

    #[cfg(unix)]
    #[test]
    fn key_file_is_private_to_owner() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node.key");
        NodeKey::load_or_create(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
