//! The VFS for the local file system.

use std::ffi::OsStr;
use std::path::Path;

use async_trait::async_trait;
use tokio::io::AsyncRead;
use tokio::sync::mpsc::{self, Receiver};

use super::{Vfs, VfsError, VfsResult};
use crate::entry::Entry;

/// The local file system.
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalVfs;

/// Make an entry from the metadata of `full`. A link gets its target.
pub(crate) fn make_entry(name: Box<OsStr>, full: &Path, meta: &std::fs::Metadata) -> Entry {
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(full)
            .ok()
            .map(|t| t.into_os_string().into_boxed_os_str());
        let resolved = std::fs::metadata(full);
        let to_dir = resolved.as_ref().is_ok_and(|m| m.is_dir());
        Entry::from_metadata(name, meta, target, to_dir).with_broken_link(resolved.is_err())
    } else {
        Entry::from_metadata(name, meta, None, false)
    }
}

#[async_trait]
impl Vfs for LocalVfs {
    fn id(&self) -> &str {
        "local"
    }

    fn is_local(&self) -> bool {
        true
    }

    fn read_dir(&self, path: &Path, batch_size: usize) -> Receiver<VfsResult<Vec<Entry>>> {
        let (tx, rx) = mpsc::channel(4);
        let path = path.to_path_buf();
        let batch_size = batch_size.max(1);
        tokio::task::spawn_blocking(move || {
            let iter = match std::fs::read_dir(&path) {
                Ok(i) => i,
                Err(e) => {
                    let _ = tx.blocking_send(Err(VfsError::from_io(&path, e)));
                    return;
                }
            };
            let mut batch = Vec::with_capacity(batch_size);
            for item in iter {
                let Ok(item) = item else { continue };
                let Ok(meta) = item.metadata() else { continue };
                let name = item.file_name().into_boxed_os_str();
                batch.push(make_entry(name, &item.path(), &meta));
                if batch.len() >= batch_size {
                    let full = std::mem::replace(&mut batch, Vec::with_capacity(batch_size));
                    if tx.blocking_send(Ok(full)).is_err() {
                        return;
                    }
                }
            }
            if !batch.is_empty() {
                let _ = tx.blocking_send(Ok(batch));
            }
        });
        rx
    }

    async fn metadata(&self, path: &Path) -> VfsResult<Entry> {
        let p = path.to_path_buf();
        let res = tokio::task::spawn_blocking(move || {
            let meta = std::fs::symlink_metadata(&p).map_err(|e| VfsError::from_io(&p, e))?;
            let name = p
                .file_name()
                .unwrap_or(p.as_os_str())
                .to_os_string()
                .into_boxed_os_str();
            Ok(make_entry(name, &p, &meta))
        })
        .await;
        match res {
            Ok(r) => r,
            Err(_) => Err(VfsError::Unsupported("metadata task failed")),
        }
    }

    async fn open_read(&self, path: &Path) -> VfsResult<Box<dyn AsyncRead + Send + Unpin>> {
        let f = tokio::fs::File::open(path)
            .await
            .map_err(|e| VfsError::from_io(path, e))?;
        Ok(Box::new(f))
    }
}
