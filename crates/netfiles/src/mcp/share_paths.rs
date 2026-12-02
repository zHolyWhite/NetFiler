use netfiles_client::{Attrs, Client, ClientError, FileKind, Inode};

use super::tools::ToolError;

pub fn components(path: &str) -> Result<Vec<&str>, ToolError> {
    let mut parts = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return Err(ToolError::new("paths cannot contain '..'")),
            name => parts.push(name),
        }
    }
    Ok(parts)
}

pub async fn resolve(client: &Client, path: &str) -> Result<(Inode, Attrs), ToolError> {
    let mut current = (
        Inode::ROOT,
        client
            .get_attr(Inode::ROOT)
            .await
            .map_err(|e| failure(e, path))?,
    );
    for name in components(path)? {
        if current.1.kind != FileKind::Directory {
            return Err(ToolError::new(format!(
                "{path}: a parent is not a directory"
            )));
        }
        current = client
            .lookup(current.0, name)
            .await
            .map_err(|error| failure(error, path))?;
    }
    Ok(current)
}

pub async fn resolve_parent<'a>(
    client: &Client,
    path: &'a str,
) -> Result<(Inode, &'a str), ToolError> {
    let parts = components(path)?;
    let Some((name, parents)) = parts.split_last() else {
        return Err(ToolError::new("the share root cannot be used here"));
    };
    let mut parent = Inode::ROOT;
    for part in parents {
        let (inode, attrs) = client
            .lookup(parent, part)
            .await
            .map_err(|error| failure(error, path))?;
        if attrs.kind != FileKind::Directory {
            return Err(ToolError::new(format!("{path}: {part} is not a directory")));
        }
        parent = inode;
    }
    Ok((parent, name))
}

pub fn failure(error: ClientError, path: &str) -> ToolError {
    ToolError::new(format!("{path}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::components;

    #[test]
    fn splits_paths_and_refuses_parent_steps() {
        assert_eq!(components("/docs//plan.md").unwrap(), ["docs", "plan.md"]);
        assert_eq!(components("a\\b").unwrap(), ["a", "b"]);
        assert!(components("").unwrap().is_empty());
        assert!(components("docs/../etc").is_err());
    }
}
