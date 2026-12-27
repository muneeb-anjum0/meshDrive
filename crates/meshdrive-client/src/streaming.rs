//! Bounded file transfers. The SDK owns no detached transfer tasks.
use super::*;
use crate::operations::{committed, filename};
use meshdrive_core::FileId;
use meshdrive_protocol::FileMetadata;
use reqwest::header::{CONTENT_LENGTH, CONTENT_TYPE};
use std::{
    fs, io,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    time::timeout,
};

/// Local observations, never estimates of server replication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// First pass to bind the server request to known content.
    Hashing,
    /// Bytes supplied to the HTTP stack.
    Uploading,
    /// Body supplied, waiting for authoritative response.
    AwaitingCommit,
    /// Bytes written to staging.
    Downloading,
    /// Checking length and digest.
    Verifying,
    /// Synchronizing and publishing the verified file.
    Publishing,
    /// Authoritative commit or durable local publication.
    Completed,
}
const BLOCK: usize = 65536;

fn destination(path: &Path, overwrite: bool) -> Result<()> {
    match path.symlink_metadata() {
        Ok(m) if !m.is_file() => Err(Error::Local),
        Ok(_) if !overwrite => Err(Error::Exists),
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(Error::Local),
        _ => Ok(()),
    }
}
// On Linux, resolve one directory at a time without following links. Keep
// this fd alive until the temp file has been published or removed, including
// when an ancestor is renamed while waiting on network traffic.
fn staging_parent(path: &Path) -> Result<(fs::File, PathBuf)> {
    use rustix::fs::{CWD, Mode, OFlags, openat};
    use std::os::fd::AsRawFd;
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    let mut fd = openat(CWD, ".", flags, Mode::empty()).map_err(|_| Error::Local)?;
    for component in path.parent().ok_or(Error::Invalid)?.components() {
        fd = openat(&fd, component.as_os_str(), flags, Mode::empty()).map_err(|_| Error::Local)?;
    }
    let pinned = PathBuf::from(format!("/proc/self/fd/{}", fd.as_raw_fd()));
    Ok((fd.into(), pinned))
}
impl Client {
    /// Stream from a regular file. Expected size and digest bind the second pass
    /// to the first. Dropping the future after dispatch leaves an uncertain outcome.
    pub async fn upload(
        &self,
        path: &Path,
        name: &str,
        rf: Option<u16>,
        progress: impl Fn(Stage, u64, u64) + Send + Sync + 'static,
    ) -> Result<FileMetadata> {
        filename(name)?;
        if rf.is_some_and(|n| ReplicationFactor::new(n).is_err()) {
            return Err(Error::Invalid);
        }
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
        let src = fs::OpenOptions::new()
            .read(true)
            .custom_flags(flags.bits() as i32)
            .open(path)?;
        let m = src.metadata()?;
        if !m.is_file() {
            return Err(Error::Local);
        }
        let size = m.len();
        let mut file = File::from_std(src);
        let mut hash = blake3::Hasher::new();
        let mut buf = vec![0; BLOCK];
        let mut count = 0u64;
        while count < size {
            let n = file.read(&mut buf).await?;
            if n == 0 {
                return Err(Error::Integrity);
            }
            hash.update(&buf[..n]);
            count = count.checked_add(n as u64).ok_or(Error::Integrity)?;
            progress(Stage::Hashing, count, size);
        }
        if count != size
            || file.read(&mut buf[..1]).await? != 0
            || file.metadata().await?.modified()? != m.modified()?
        {
            return Err(Error::Integrity);
        }
        file.rewind().await?;
        let digest = hash.finalize().to_string();
        let mut req = self
            .request(Method::POST, "files")
            .header(CONTENT_TYPE, "application/octet-stream")
            .header(CONTENT_LENGTH, size)
            .header("x-expected-size", size)
            .header("x-expected-digest", &digest);
        if name.is_ascii() && name.trim() == name {
            req = req.header("x-file-name", name)
        } else {
            use std::fmt::Write;
            let mut hex = String::new();
            for b in name.bytes() {
                write!(hex, "{b:02x}").map_err(|_| Error::Invalid)?
            }
            req = req.header("x-file-name-hex", hex);
        }
        if let Some(n) = rf {
            req = req.header("x-replication-factor", n)
        }
        let (tx, mut rx) = tokio::sync::watch::channel(0u64);
        let stream = futures_util::stream::try_unfold(
            (file, tx, 0u64),
            move |(mut file, tx, sent)| async move {
                if sent == size {
                    return Ok::<_, io::Error>(None);
                }
                let mut buf = vec![0; (size - sent).min(BLOCK as u64) as usize];
                let n = file.read(&mut buf).await?;
                if n == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                buf.truncate(n);
                let sent = sent + n as u64;
                tx.send_replace(sent);
                Ok(Some((buf, (file, tx, sent))))
            },
        );
        let send = req.body(reqwest::Body::wrap_stream(stream)).send();
        tokio::pin!(send);
        // Do not impose the metadata deadline on actively streaming bodies.
        let mut closed = false;
        if size == 0 {
            progress(Stage::AwaitingCommit, 0, 0)
        }
        let response = loop {
            tokio::select! {
                r = &mut send => break r.map_err(|e| if e.is_connect() { network(e) } else { Error::Unknown })?,
                changed = rx.changed(), if !closed => {
                    closed = changed.is_err();
                    if !closed {
                        let n = *rx.borrow_and_update();
                        progress(Stage::Uploading, n, size);
                        if n == size {
                            progress(Stage::AwaitingCommit, n, size);
                        }
                    }
                }
                _ = tokio::time::sleep(self.timeout) => return Err(Error::Unknown)
            }
        };
        let result: FileMetadata = timeout(self.timeout, async {
            bounded(check(response, 201).await?, 4 * 1024 * 1024).await
        })
        .await
        .map_err(|_| Error::Unknown)?
        .map_err(uncertainty)?;
        if *rx.borrow() != size
            || committed(&result).is_err()
            || result.name != name
            || result.size_bytes.as_u64() != size
            || result.file_plaintext_digest.to_string() != digest
            || result.effective_replication_factor
                != rf.unwrap_or(self.readiness.effective_replication_factor)
        {
            return Err(Error::Unknown);
        }
        progress(Stage::Completed, size, size);
        Ok(result)
    }
    /// Stream into a private sibling, then sync and publish atomically. The caller
    /// must control the parent directory. With no path, use a safe remote basename.
    pub async fn download(
        &self,
        id: FileId,
        output: Option<&Path>,
        overwrite: bool,
        progress: impl Fn(Stage, u64, u64),
    ) -> Result<FileMetadata> {
        let file = self.inspect(id).await?.file;
        if file.state == "DELETED" {
            return Err(Error::NotFound);
        }
        let path = match output {
            Some(p) => p,
            None => {
                filename(&file.name)?;
                Path::new(&file.name)
            }
        };
        let (dir, parent) = staging_parent(path)?;
        let pinned = parent.join(path.file_name().ok_or(Error::Invalid)?);
        let path = pinned.as_path();
        destination(path, overwrite)?;
        let temp = tempfile::NamedTempFile::new_in(&parent)?;
        let mut out = File::from_std(temp.as_file().try_clone()?);
        let mut response = timeout(self.timeout, async {
            let response = self
                .request(Method::GET, &format!("files/{id}/download"))
                .send()
                .await
                .map_err(network)?;
            check(response, 200).await
        })
        .await
        .map_err(|_| Error::Timeout)??;
        let size = file.size_bytes.as_u64();
        let digest = file.file_plaintext_digest.to_string();
        let headers = response.headers();
        if headers
            .get(CONTENT_TYPE)
            .is_none_or(|v| v != "application/octet-stream")
            || headers.contains_key("content-encoding")
        {
            return Err(Error::Malformed);
        }
        if response.content_length() != Some(size)
            || headers.get_all("x-meshdrive-file-digest").iter().count() != 1
            || headers
                .get("x-meshdrive-file-digest")
                .is_none_or(|v| v != digest.as_str())
        {
            return Err(Error::Integrity);
        }
        let mut hash = blake3::Hasher::new();
        let mut count = 0u64;
        while let Some(buf) = timeout(self.timeout, response.chunk())
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|_| Error::Integrity)?
        {
            count = count
                .checked_add(buf.len() as u64)
                .ok_or(Error::Integrity)?;
            if count > size {
                return Err(Error::Integrity);
            }
            hash.update(&buf);
            out.write_all(&buf).await?;
            progress(Stage::Downloading, count, size);
        }
        progress(Stage::Verifying, count, size);
        if count != size || hash.finalize().to_string() != digest {
            return Err(Error::Integrity);
        }
        progress(Stage::Publishing, count, size);
        out.flush().await?;
        out.sync_all().await?;
        drop(out);
        // No suspension between publication and directory synchronization.
        destination(path, overwrite)?;
        if overwrite {
            temp.persist(path)
        } else {
            temp.persist_noclobber(path)
        }
        .map_err(|e| {
            if e.error.kind() == io::ErrorKind::AlreadyExists {
                Error::Exists
            } else {
                Error::Local
            }
        })?;
        dir.sync_all().map_err(|_| Error::Sync)?;
        progress(Stage::Completed, size, size);
        Ok(file)
    }
}
