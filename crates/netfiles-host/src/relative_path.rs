use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelativePath(String);

impl RelativePath {
    pub fn root() -> Self {
        Self(String::new())
    }

    pub fn from_stored(path: String) -> Self {
        Self(path)
    }

    pub fn as_stored(&self) -> &str {
        &self.0
    }

    pub fn join(&self, validated_name: &str) -> Self {
        if self.0.is_empty() {
            Self(validated_name.to_owned())
        } else {
            Self(format!("{}/{validated_name}", self.0))
        }
    }

    pub fn to_fs_path(&self) -> PathBuf {
        if self.0.is_empty() {
            PathBuf::from(".")
        } else {
            self.0.split('/').collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::RelativePath;

    #[test]
    fn root_maps_to_the_share_directory() {
        assert_eq!(RelativePath::root().to_fs_path(), PathBuf::from("."));
    }

    #[test]
    fn joins_with_forward_slashes_and_maps_to_components() {
        let path = RelativePath::root().join("docs").join("plan.md");
        assert_eq!(path.as_stored(), "docs/plan.md");
        assert_eq!(
            path.to_fs_path(),
            ["docs", "plan.md"].iter().collect::<PathBuf>()
        );
    }
}
