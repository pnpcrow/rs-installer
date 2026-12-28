//! Only move files we own. A rollback must never recursively remove the user's directory.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

pub struct Changes {
    backup: Option<TempDir>,
    moves: Vec<(PathBuf, PathBuf)>,
    created: Vec<PathBuf>,
}
impl Changes {
    pub fn new(parent: &Path) -> Result<Self> {
        Ok(Self {
            backup: Some(
                tempfile::Builder::new()
                    .prefix(".rsi-backup-")
                    .tempdir_in(parent)?,
            ),
            moves: Vec::new(),
            created: Vec::new(),
        })
    }
    pub fn remove(&mut self, old: &Path) -> Result<()> {
        self.move_to_backup(old).map(|_| ())
    }
    /// Check the file that actually moved, even if it was replaced after detection.
    pub fn remove_verified(&mut self, old: &Path, expected: &str) -> Result<()> {
        #[cfg(windows)]
        let _dirs = crate::locked::parents(old.parent().context("missing parent")?)?;
        let moved = self.move_to_backup(old)?;
        crate::model::reject_link(&moved)?;
        ensure!(
            crate::package::digest(&moved)? == expected,
            "File changed during migration: {}",
            old.display()
        );
        Ok(())
    }
    fn move_to_backup(&mut self, old: &Path) -> Result<PathBuf> {
        ensure!(old.is_file(), "not a regular file: {}", old.display());
        let to = self
            .backup
            .as_ref()
            .unwrap()
            .path()
            .join(self.moves.len().to_string());
        self.rename(old, &to)?;
        Ok(to)
    }
    pub fn add(&mut self, from: &Path, path: &Path) -> Result<()> {
        ensure!(
            !path.try_exists()?,
            "기존 파일과 충돌합니다: {}",
            path.display()
        );
        let mut dirs = Vec::new();
        for parent in path.ancestors().skip(1) {
            if parent.try_exists()? {
                break;
            }
            dirs.push(parent.to_owned());
        }
        for dir in dirs.into_iter().rev() {
            fs::create_dir(&dir)?;
            self.created.push(dir);
        }
        self.rename(from, path)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        fs::rename(from, to)
            .with_context(|| format!("파일 이동 실패: {} → {}", from.display(), to.display()))?;
        self.moves.push((to.to_owned(), from.to_owned()));
        Ok(())
    }
    pub fn commit(mut self) {
        self.moves.clear();
        self.created.clear();
    }
}
impl Drop for Changes {
    fn drop(&mut self) {
        for (from, to) in self.moves.iter().rev() {
            if let Err(e) = fs::rename(from, to) {
                crate::diagnostic(format_args!(
                    "rollback {} → {} failed: {e}",
                    from.display(),
                    to.display()
                ));
                if let Some(tmp) = self.backup.take() {
                    crate::diagnostic(format_args!("recovery directory: {}", tmp.keep().display()));
                }
            }
        }
        for dir in self.created.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restores_after_late_error() -> Result<()> {
        let root = tempfile::tempdir()?;
        let old = root.path().join("original");
        let tmp = root.path().join("new");
        fs::write(&old, b"original")?;
        fs::write(&tmp, b"new")?;
        {
            let mut changes = Changes::new(root.path())?;
            changes.remove(&old)?;
            changes.add(&tmp, &old)?;
            assert!(changes.add(&tmp, &old).is_err());
        }
        assert_eq!(fs::read(old)?, b"original");
        Ok(())
    }
}
