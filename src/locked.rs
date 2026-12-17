use crate::model::reject_link;
use anyhow::{Context, Result, ensure};
use std::{fs::File, os::windows::fs::OpenOptionsExt, path::Path};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

pub fn parents(dir: &Path) -> Result<Vec<File>> {
    let paths: Vec<_> = dir
        .ancestors()
        .filter(|p| p.file_name().is_some())
        .collect();
    paths.into_iter().rev().map(|p| lock(p, true)).collect()
}
// Keep directories from being renamed and verified files from being modified or
// replaced between verification and use. Refuse junctions and symlinks.
pub fn lock(path: &Path, dir: bool) -> Result<File> {
    reject_link(path)?;
    let mut opts = File::options();
    opts.read(true);
    if dir {
        opts.access_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0);
    } else {
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .share_mode(FILE_SHARE_READ.0);
    }
    let file = opts
        .open(path)
        .with_context(|| format!("cannot lock {}", path.display()))?;
    reject_link(path)?;
    ensure!(
        if dir {
            file.metadata()?.is_dir()
        } else {
            file.metadata()?.is_file()
        },
        "invalid path: {}",
        path.display()
    );
    Ok(file)
}
