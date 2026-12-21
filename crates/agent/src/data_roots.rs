//! Data roots: the folders this agent may read (docs/design/samplesheets.md
//! §2, DESIGN.md §8.4 layer 1).
//!
//! Whoever runs the agent names them (`agent serve --data-root`); the
//! control plane can't change them, because it never touches this machine.
//! Every path the control plane sends is checked against them before it is
//! used, so a compromised or buggy control plane can't make the agent read
//! `/etc/shadow` or someone's home directory.
//!
//! The check is on the path *after* resolving it fully
//! (`std::fs::canonicalize`: absolute, no `.` or `..`, every symbolic link
//! followed). Checking the text isn't enough: `/data/seq/../../etc` starts
//! with `/data/seq`, and `/data/seq/link` can be a symbolic link to `/etc`.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

/// A list of folders, each already resolved. Cloning is cheap enough
/// (a few paths) that the serve loop can hand copies to its tasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataRoots {
    roots: Vec<PathBuf>,
}

impl DataRoots {
    /// Resolve each folder. Fails if there are none, or if one doesn't
    /// exist or isn't a directory: a typo in a data root should stop the
    /// agent at startup, not surface later as "file outside data roots".
    pub fn new(dirs: &[PathBuf]) -> anyhow::Result<DataRoots> {
        if dirs.is_empty() {
            bail!("no data roots: name at least one folder this agent may read with --data-root");
        }
        let mut roots = Vec::new();
        for dir in dirs {
            let resolved = std::fs::canonicalize(dir)
                .with_context(|| format!("data root {}", dir.display()))?;
            if !resolved.is_dir() {
                bail!("data root {} is not a directory", dir.display());
            }
            // Duplicates (the same folder named twice, or through a link)
            // would only make the list the UI shows confusing.
            if !roots.contains(&resolved) {
                roots.push(resolved);
            }
        }
        Ok(DataRoots { roots })
    }

    /// The resolved folders, in the order given.
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// These roots and some more, such as the agent's own work directory,
    /// where earlier jobs' outputs are. Each extra folder is created if it
    /// doesn't exist yet, so it can be resolved.
    pub fn including(&self, extra: &[&Path]) -> anyhow::Result<DataRoots> {
        let mut dirs = self.roots.clone();
        for dir in extra {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
            dirs.push(dir.to_path_buf());
        }
        DataRoots::new(&dirs)
    }

    /// The fully resolved path, if it is inside a root. The error is a
    /// sentence for a person: it goes into a job's warnings, or back to the
    /// UI.
    ///
    /// `tokio::fs::canonicalize` runs the system call on tokio's blocking
    /// pool, since it touches the disk.
    pub async fn resolve(&self, path: &Path) -> Result<PathBuf, String> {
        let resolved = tokio::fs::canonicalize(path)
            .await
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if self.contains(&resolved) {
            Ok(resolved)
        } else {
            Err(format!(
                "{} is outside this agent's data roots ({})",
                path.display(),
                self.describe()
            ))
        }
    }

    /// Is an already-resolved path inside a root? `Path::starts_with`
    /// compares whole components, so `/data/seqX` is not inside
    /// `/data/seq`, as a string comparison would claim.
    fn contains(&self, resolved: &Path) -> bool {
        self.roots.iter().any(|root| resolved.starts_with(root))
    }

    fn describe(&self) -> String {
        let names: Vec<String> = self
            .roots
            .iter()
            .map(|root| root.display().to_string())
            .collect();
        names.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    /// A data root holding one file, and a folder outside it holding a
    /// secret.
    struct Setup {
        root: tempfile::TempDir,
        outside: tempfile::TempDir,
    }

    fn setup() -> Setup {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("run1")).unwrap();
        std::fs::write(root.path().join("run1/A_R1.fq"), "@r\n").unwrap();
        std::fs::write(outside.path().join("secret"), "hush").unwrap();
        Setup { root, outside }
    }

    fn roots(setup: &Setup) -> DataRoots {
        DataRoots::new(&[setup.root.path().to_path_buf()]).unwrap()
    }

    #[tokio::test]
    async fn accepts_a_file_inside_a_root() {
        let setup = setup();
        let file = setup.root.path().join("run1/A_R1.fq");
        let resolved = roots(&setup).resolve(&file).await.unwrap();
        assert_eq!(resolved, std::fs::canonicalize(&file).unwrap());
    }

    #[tokio::test]
    async fn refuses_a_file_outside_every_root() {
        let setup = setup();
        let err = roots(&setup)
            .resolve(&setup.outside.path().join("secret"))
            .await
            .unwrap_err();
        assert!(err.contains("outside this agent's data roots"), "{err}");
    }

    #[tokio::test]
    async fn dot_dot_cannot_climb_out() {
        let setup = setup();
        // Textually this starts with the root; resolved, it doesn't.
        let sneaky = setup
            .root
            .path()
            .join("run1/../..")
            .join(setup.outside.path().file_name().unwrap())
            .join("secret");
        let err = roots(&setup).resolve(&sneaky).await.unwrap_err();
        assert!(err.contains("outside"), "{err}");
    }

    #[tokio::test]
    async fn a_symbolic_link_out_of_the_root_is_refused() {
        let setup = setup();
        let link = setup.root.path().join("run1/link");
        symlink(setup.outside.path().join("secret"), &link).unwrap();
        let err = roots(&setup).resolve(&link).await.unwrap_err();
        assert!(err.contains("outside"), "{err}");
    }

    #[tokio::test]
    async fn a_symbolic_link_within_the_root_is_fine() {
        let setup = setup();
        let link = setup.root.path().join("alias.fq");
        symlink(setup.root.path().join("run1/A_R1.fq"), &link).unwrap();
        assert!(roots(&setup).resolve(&link).await.is_ok());
    }

    #[tokio::test]
    async fn a_sibling_whose_name_starts_like_the_root_is_outside() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("seq");
        let sibling = parent.path().join("seqX");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&sibling).unwrap();
        std::fs::write(sibling.join("f.fq"), "@r\n").unwrap();
        let roots = DataRoots::new(&[root]).unwrap();
        assert!(roots.resolve(&sibling.join("f.fq")).await.is_err());
    }

    #[tokio::test]
    async fn a_missing_file_is_an_error_naming_it() {
        let setup = setup();
        let missing = setup.root.path().join("nope.fq");
        let err = roots(&setup).resolve(&missing).await.unwrap_err();
        assert!(err.contains("nope.fq"), "{err}");
    }

    #[test]
    fn needs_at_least_one_existing_directory() {
        assert!(DataRoots::new(&[]).is_err());
        assert!(DataRoots::new(&[PathBuf::from("/no/such/folder")]).is_err());
        let file = tempfile::NamedTempFile::new().unwrap();
        let err = DataRoots::new(&[file.path().to_path_buf()]).unwrap_err();
        assert!(err.to_string().contains("not a directory"), "{err}");
    }

    #[test]
    fn including_adds_and_creates_folders() {
        let setup = setup();
        let work = setup.outside.path().join("work");
        let more = roots(&setup).including(&[&work]).unwrap();
        assert!(work.is_dir());
        assert_eq!(more.roots().len(), 2);
    }
}
