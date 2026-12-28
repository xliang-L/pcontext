//! The daemon owns the lock for its entire serving lifetime. No admin token is written to disk.
//! Local launches place a single-use digest in this user's private runtime directory.
use std::fs::{self, File};
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::time::Duration;

use crate::{build_router, spawn_auto_sync_loop, spawn_vault_autolock_loop, AppState, DaemonError};
use pcontext_core::{endpoint::Endpoint, files, PContextStore};
use sha2::{Digest, Sha256};

pub struct LocalDaemon {
    state: AppState,
    listener: TcpListener,
    _lock: File,
    _tickets: tempfile::TempDir,
}

impl LocalDaemon {
    /// Only implicit ports may fall back. Never send a login link to another service
    /// that happens to have the configured port open.
    pub fn bind_preferred(state: AppState, addr: SocketAddr) -> Result<Self, DaemonError> {
        match Self::bind(state.clone(), addr) {
            Err(DaemonError::Io(e))
                if e.kind() == io::ErrorKind::AddrInUse
                    && addr.port() != 0
                    && Endpoint::active(&state.store)?.is_none() =>
            {
                Self::bind(state, SocketAddr::new(addr.ip(), 0))
            }
            result => result,
        }
    }

    pub fn bind(state: AppState, addr: SocketAddr) -> Result<Self, DaemonError> {
        state.store.ensure_initialized()?;
        if !addr.ip().is_loopback() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "PContext requires a loopback address",
            )
            .into());
        }
        let runtime = state.store.runtime_dir();
        fs::create_dir_all(&runtime)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700))?;
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(runtime.join("daemon.lock"))?;
        lock.try_lock().map_err(|_| {
            io::Error::new(
                io::ErrorKind::AddrInUse,
                "A daemon is running for this home. Open it with pcontext web.",
            )
        })?;
        let listener = TcpListener::bind(addr).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("Could not bind {addr}: {e}. Choose another port with --port."),
            )
        })?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        state.set_listen_port(addr.port());
        let endpoint = Endpoint {
            addr,
            instance: state.instance.clone(),
        };
        let tickets = tempfile::Builder::new()
            .prefix(&endpoint.instance)
            .rand_bytes(0)
            .tempdir_in(&runtime)?;
        // A dedicated local capability for proposals and human-reviewed reads.
        // It cannot authorize other APIs. A new process always rotates it.
        files::write_atomic(
            &runtime.join("moments-bridge"),
            state.moments_token.as_bytes(),
        )?;
        files::write_atomic(
            &runtime.join("daemon.json"),
            serde_json::to_vec(&endpoint).map_err(io::Error::other)?,
        )?;
        // Only this daemon can own active leases for this store. Clear abandoned plaintext
        // after a crash, but never remove arbitrary user files in the runtime tree.
        if let Ok(entries) = fs::read_dir(runtime.join("ephemeral")) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| uuid::Uuid::parse_str(s).is_ok())
                {
                    pcontext_vault::zeroize_and_remove_file(&path).map_err(io::Error::other)?;
                }
            }
        }
        Ok(Self {
            state,
            listener,
            _lock: lock,
            _tickets: tickets,
        })
    }

    pub fn endpoint(&self) -> io::Result<Endpoint> {
        Ok(Endpoint {
            addr: self.listener.local_addr()?,
            instance: self.state.instance.clone(),
        })
    }

    pub async fn serve(self) -> Result<(), DaemonError> {
        let listener = tokio::net::TcpListener::from_std(self.listener)?;
        spawn_auto_sync_loop(self.state.clone());
        spawn_vault_autolock_loop(self.state.clone());
        axum::serve(listener, build_router(self.state)).await?;
        Ok(())
    }
}

fn ticket_path(store: &PContextStore, instance: &str, ticket: &str) -> PathBuf {
    use base64::Engine;
    let hash =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(ticket.as_bytes()));
    store.runtime_dir().join(instance).join(hash)
}

pub fn launch_url(store: &PContextStore) -> Result<String, DaemonError> {
    let info = Endpoint::active(store)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "No active PContext daemon"))?;
    let ticket = crate::state::generate_session_token();
    let path = ticket_path(store, &info.instance, &ticket);
    files::create_new(&path, b"")?;
    Ok(format!("{}/auth?ticket={ticket}", info.base()))
}

pub(crate) fn consume_ticket(state: &AppState, ticket: &str) -> bool {
    if ticket.len() != 64 || !ticket.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let path = ticket_path(&state.store, &state.instance, ticket);
    let fresh = path.symlink_metadata().is_ok_and(|m| {
        m.is_file()
            && m.modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|d| d < Duration::from_secs(90))
    });
    fresh && fs::remove_file(path).is_ok()
}
