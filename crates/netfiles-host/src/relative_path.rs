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

    pub fn parent(&self) -> Option<Self> {
        if self.0.is_empty() {
            return None;
        }
        Some(match self.0.rsplit_once('/') {
            Some((parent, _)) => Self(parent.to_owned()),
            None => Self::root(),
        })
    }

    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|name| !name.is_empty())
    }

    pub fn moved(&self, from: &RelativePath, to: &RelativePath) -> Self {
        self.components()
            .skip(from.components().count())
            .fold(to.clone(), |path, name| path.join(name))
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

    #[test]
    fn parent_walks_up_to_the_root() {
        let path = RelativePath::root().join("a").join("b");
        let parent = path.parent().unwrap();
        assert_eq!(parent.as_stored(), "a");
        assert_eq!(parent.parent(), Some(RelativePath::root()));
        assert_eq!(RelativePath::root().parent(), None);
    }

    #[test]
    fn moving_replaces_the_prefix() {
        let from = RelativePath::root().join("a");
        let to = RelativePath::root().join("z").join("new");
        let inside = from.join("b").join("c.txt");
        assert_eq!(inside.moved(&from, &to).as_stored(), "z/new/b/c.txt");
        assert_eq!(from.moved(&from, &to), to);
    }
}
