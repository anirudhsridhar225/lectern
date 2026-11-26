//! `lectern/blob/1`: book files between paired devices.
//!
//! Book ids are the sha256 of the file, so the receiver needs no trust in the sender: it
//! hashes while writing to `books/.partial/<id>.part` and only renames into place when
//! the digest matches. A partial file survives an interrupted transfer, and the next
//! attempt resumes from its length (from any peer). Bytes that don't hash to the id are
//! discarded and the next peer is tried from scratch.
use std::{
    collections::HashMap,
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};

use iroh::{
    endpoint::Connection,
    protocol::{AcceptError, ProtocolHandler},
    EndpointAddr, EndpointId,
};
use lectern_proto::p2p::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use super::{Node, Store};

const CHUNK: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq)]
pub struct FetchStats {
    /// Bytes already on disk from an earlier, interrupted attempt.
    pub resumed_from: u64,
    /// Bytes received in this attempt.
    pub received: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    #[error("this book isn't available on any connected device")]
    Unavailable,
    #[error("received data didn't match the book (from {peer}); discarded")]
    Tampered { peer: String },
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// Per-book download locks, so two callers never write the same partial file.
pub(super) type DownloadLocks = std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>;

pub(super) fn partial_path(books_dir: &Path, id: &str) -> PathBuf {
    books_dir.join(".partial").join(format!("{id}.part"))
}

async fn read_header(recv: &mut iroh::endpoint::RecvStream) -> anyhow::Result<BlobHeader> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    anyhow::ensure!(len <= 4096, "blob header too large");
    let mut buf = vec![0u8; len];
    recv.read_exact(&mut buf).await?;
    Ok(serde_json::from_slice(&buf)?)
}

async fn write_header(send: &mut iroh::endpoint::SendStream, h: &BlobHeader) -> anyhow::Result<()> {
    let body = serde_json::to_vec(h)?;
    send.write_all(&(body.len() as u32).to_be_bytes()).await?;
    send.write_all(&body).await?;
    Ok(())
}

impl Node {
    async fn connect_blob(&self, node_id: &str) -> anyhow::Result<Connection> {
        let id: EndpointId = node_id.parse()?;
        let addr = match self.store.peer_addr(node_id)? {
            Some(json) => serde_json::from_str::<EndpointAddr>(&json).unwrap_or_else(|_| EndpointAddr::new(id)),
            None => EndpointAddr::new(id),
        };
        let connect = self.endpoint().connect(addr, ALPN_BLOB);
        tokio::time::timeout(std::time::Duration::from_secs(20), connect)
            .await
            .map_err(|_| anyhow::anyhow!("timed out connecting"))?
            .map_err(Into::into)
    }

    /// Paired devices, most recently seen first: the likeliest to be online.
    fn blob_candidates(&self) -> anyhow::Result<Vec<String>> {
        let mut peers = self.store.peers(&self.id())?;
        peers.sort_by_key(|p| std::cmp::Reverse(p.last_seen));
        Ok(peers.into_iter().map(|p| p.node_id).collect())
    }

    /// Make sure book `id`'s file is on this device, fetching it from a peer if needed.
    pub async fn fetch_blob(&self, id: &str) -> Result<FetchStats, BlobError> {
        if !valid_blob_id(id) {
            return Err(anyhow::anyhow!("invalid book id").into());
        }
        let lock = {
            let mut locks = self.downloads.lock().unwrap_or_else(|e| e.into_inner());
            locks.entry(id.to_string()).or_default().clone()
        };
        let _guard = lock.lock().await;
        let Some(want) = self.store.wanted_file(id)? else {
            return Err(anyhow::anyhow!("no such book").into());
        };
        let dest = crate::library::book_path(self.store.books_dir(), id, &want.kind);
        if want.local && dest.exists() {
            return Ok(FetchStats::default());
        }
        let mut last = BlobError::Unavailable;
        let part = partial_path(self.store.books_dir(), id);
        for peer in self.blob_candidates()? {
            let resuming = part.exists();
            let mut result = self.fetch_from(&peer, id, want.size, &dest).await;
            // The bad bytes may have been in the partial file from an earlier attempt
            // (it's been discarded now): give this peer one clean try from byte 0.
            if resuming && matches!(result, Err(BlobError::Tampered { .. })) {
                result = self.fetch_from(&peer, id, want.size, &dest).await;
            }
            match result {
                Ok(stats) => {
                    self.store.mark_downloaded(id)?;
                    return Ok(stats);
                }
                // Not there, offline, or bad bytes: try the next device. Keep the most
                // telling error (tampering beats "not found").
                Err(e @ BlobError::Tampered { .. }) => last = e,
                Err(BlobError::Unavailable) => {}
                Err(e) => {
                    if !matches!(last, BlobError::Tampered { .. }) {
                        last = e;
                    }
                }
            }
        }
        Err(last)
    }

    async fn fetch_from(&self, peer: &str, id: &str, expected: i64, dest: &Path) -> Result<FetchStats, BlobError> {
        let part = partial_path(self.store.books_dir(), id);
        tokio::fs::create_dir_all(part.parent().expect("has parent")).await.map_err(anyhow::Error::from)?;
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .read(true)
            .open(&part)
            .await
            .map_err(anyhow::Error::from)?;
        let offset = file.metadata().await.map_err(anyhow::Error::from)?.len();

        let conn = self.connect_blob(peer).await?;
        let (mut send, mut recv) = conn.open_bi().await.map_err(anyhow::Error::from)?;
        let req = BlobRequest { id: id.into(), offset, head: false };
        send.write_all(&serde_json::to_vec(&req).map_err(anyhow::Error::from)?).await.map_err(anyhow::Error::from)?;
        send.finish().map_err(anyhow::Error::from)?;
        let size = match read_header(&mut recv).await? {
            BlobHeader::Ok { size } => size,
            BlobHeader::NotFound => return Err(BlobError::Unavailable),
        };
        let discard = |why: &str| {
            let _ = std::fs::remove_file(&part);
            anyhow::anyhow!("{why}")
        };
        if size > MAX_BLOB || (expected > 0 && size != expected as u64) {
            return Err(BlobError::Tampered { peer: peer.into() });
        }
        if offset > size {
            return Err(discard("partial download is longer than the book; starting over").into());
        }

        // Hash what's already on disk, then everything that arrives.
        let mut hasher = Sha256::new();
        if offset > 0 {
            file.seek(std::io::SeekFrom::Start(0)).await.map_err(anyhow::Error::from)?;
            let mut buf = vec![0u8; CHUNK];
            loop {
                let n = file.read(&mut buf).await.map_err(anyhow::Error::from)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
        }
        let mut received = 0u64;
        let mut buf = vec![0u8; CHUNK];
        while let Some(n) = recv.read(&mut buf).await.map_err(anyhow::Error::from)? {
            if offset + received + n as u64 > size {
                let _ = std::fs::remove_file(&part);
                return Err(BlobError::Tampered { peer: peer.into() });
            }
            file.write_all(&buf[..n]).await.map_err(anyhow::Error::from)?;
            hasher.update(&buf[..n]);
            received += n as u64;
            #[cfg(test)]
            if self.test_stop_after.load(std::sync::atomic::Ordering::Relaxed) <= offset + received {
                file.flush().await.map_err(anyhow::Error::from)?;
                return Err(anyhow::anyhow!("simulated interruption").into());
            }
        }
        file.flush().await.map_err(anyhow::Error::from)?;
        file.sync_all().await.map_err(anyhow::Error::from)?;
        conn.close(0u32.into(), b"done");
        if offset + received != size {
            // Interrupted: keep the partial file for the next attempt.
            return Err(anyhow::anyhow!("transfer ended early ({} of {size} bytes)", offset + received).into());
        }
        if hex::encode(hasher.finalize()) != id {
            let _ = std::fs::remove_file(&part);
            return Err(BlobError::Tampered { peer: peer.into() });
        }
        tokio::fs::rename(&part, dest).await.map_err(anyhow::Error::from)?;
        Ok(FetchStats { resumed_from: offset, received })
    }

    /// True if some reachable paired device has book `id`'s file. Used before removing
    /// the local copy, so "Remove download" never deletes the last copy.
    pub async fn available_elsewhere(&self, id: &str) -> bool {
        if !valid_blob_id(id) {
            return false;
        }
        for peer in self.blob_candidates().unwrap_or_default() {
            let probe = async {
                let conn = self.connect_blob(&peer).await?;
                let (mut send, mut recv) = conn.open_bi().await?;
                send.write_all(&serde_json::to_vec(&BlobRequest { id: id.into(), offset: 0, head: true })?).await?;
                send.finish()?;
                let h = read_header(&mut recv).await?;
                conn.close(0u32.into(), b"done");
                anyhow::Ok(matches!(h, BlobHeader::Ok { .. }))
            };
            if probe.await.unwrap_or(false) {
                return true;
            }
        }
        false
    }

    /// Fetch every synced book whose file isn't here yet, if this device downloads
    /// automatically. Returns how many arrived.
    pub async fn download_missing(&self) -> usize {
        let policy = crate::scope::download_policy(&self.store.db()).unwrap_or(crate::scope::DOWNLOAD_ON_OPEN);
        if policy != crate::scope::DOWNLOAD_AUTO {
            return 0;
        }
        let mut n = 0;
        for id in self.store.missing_files().unwrap_or_default() {
            // Default stats: already here (another call fetched it meanwhile).
            if self.fetch_blob(&id).await.is_ok_and(|s| s != FetchStats::default()) {
                n += 1;
            }
        }
        n
    }
}

pub(super) struct BlobHandler {
    pub store: Arc<Store>,
}

impl fmt::Debug for BlobHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BlobHandler")
    }
}

impl BlobHandler {
    async fn serve(&self, conn: &Connection) -> anyhow::Result<()> {
        let remote = conn.remote_id().to_string();
        while let Ok((mut send, mut recv)) = conn.accept_bi().await {
            let req: BlobRequest = serde_json::from_slice(&recv.read_to_end(4096).await?)?;
            // Per request: the remote may be removed while this connection is open.
            anyhow::ensure!(self.store.trusts(&remote)?, "not a paired device");
            let file = if valid_blob_id(&req.id) { self.store.shared_file(&req.id)? } else { None };
            let Some(path) = file else {
                write_header(&mut send, &BlobHeader::NotFound).await?;
                send.finish()?;
                continue;
            };
            let mut f = tokio::fs::File::open(&path).await?;
            let size = f.metadata().await?.len();
            if req.offset > size {
                write_header(&mut send, &BlobHeader::NotFound).await?;
                send.finish()?;
                continue;
            }
            write_header(&mut send, &BlobHeader::Ok { size }).await?;
            if !req.head {
                f.seek(std::io::SeekFrom::Start(req.offset)).await?;
                let mut buf = vec![0u8; CHUNK];
                loop {
                    let n = f.read(&mut buf).await?;
                    if n == 0 {
                        break;
                    }
                    send.write_all(&buf[..n]).await?;
                }
            }
            send.finish()?;
        }
        Ok(())
    }
}

impl ProtocolHandler for BlobHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let remote = conn.remote_id().to_string();
        if !self.store.trusts(&remote).unwrap_or(false) {
            conn.close(1u32.into(), b"not paired");
            return Err(AcceptError::from(std::io::Error::other("not a paired device")));
        }
        // A reader that hangs up mid-file is normal (it will resume); don't treat it as an error.
        let _ = self.serve(&conn).await;
        Ok(())
    }
}
