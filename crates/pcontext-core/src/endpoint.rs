//! Non-secret local daemon discovery shared by CLI, desktop and stdio MCP.
use std::fs::{self, File, TryLockError};
use std::io;
use std::net::SocketAddr;

use crate::{CoreError, PContextStore, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Endpoint {
    pub addr: SocketAddr,
    pub instance: String,
}

impl Endpoint {
    pub fn base(&self) -> String {
        format!("http://{}", self.addr)
    }
    pub fn active(store: &PContextStore) -> Result<Option<Self>> {
        let path = store.runtime_dir().join("daemon.lock");
        let file = match File::options().read(true).write(true).open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        match file.try_lock() {
            Ok(()) => return Ok(None), // stale address following a crash
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        let info: Self =
            serde_json::from_slice(&fs::read(store.runtime_dir().join("daemon.json"))?)
                .map_err(|e| CoreError::Conflict(format!("Invalid daemon address: {e}")))?;
        if !info.addr.ip().is_loopback()
            || info.addr.port() == 0
            || info.instance.len() != 32
            || !info.instance.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(CoreError::Conflict("Invalid local daemon endpoint".into()));
        }
        Ok(Some(info))
    }
}
