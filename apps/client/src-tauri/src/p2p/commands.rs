//! Tauri commands for Settings → Devices. The node starts lazily: on launch only if this
//! device already has peers, otherwise the first time the user opens pairing. Until then
//! Lectern opens no sockets and publishes nothing.
use std::{sync::Arc, time::Duration};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use super::{NetConfig, Node, PeerInfo, Store, SyncReport};
use crate::{error::Result, state::AppState};

const AUTO_SYNC_EVERY: Duration = Duration::from_secs(5 * 60);

fn store(state: &AppState) -> Arc<Store> {
    Arc::new(Store::new(
        state.db.clone(),
        state.books_dir.clone(),
        state.device_id.clone(),
        Arc::new(crate::secrets::OsSecrets),
    ))
}

/// The running node, starting it if needed.
pub async fn ensure_node(app: &AppHandle) -> anyhow::Result<Arc<Node>> {
    let state = app.state::<AppState>();
    let mut slot = state.p2p.lock().await;
    if let Some(node) = slot.as_ref() {
        return Ok(node.clone());
    }
    let net = NetConfig::load(&state.db())?;
    let node = Node::spawn(store(&state), &net).await?;
    let handle = app.clone();
    node.spawn_auto_sync(AUTO_SYNC_EVERY, move |report| {
        let _ = handle.emit("p2p-synced", report.clone());
    });
    *slot = Some(node.clone());
    Ok(node)
}

/// Start P2P at launch if this device has been paired before.
pub async fn start_if_paired(app: AppHandle) {
    let paired = {
        let state = app.state::<AppState>();
        let db = state.db();
        db.query_row("SELECT EXISTS(SELECT 1 FROM peers WHERE deleted=0)", [], |r| r.get::<_, bool>(0)).unwrap_or(false)
    };
    if paired {
        if let Err(e) = ensure_node(&app).await {
            eprintln!("p2p: failed to start: {e:#}");
        }
    }
}

#[derive(Serialize)]
pub struct DevicesStatus {
    /// This device's iroh node id, `None` while P2P hasn't started.
    node_id: Option<String>,
    name: String,
    net: NetConfig,
    peers: Vec<PeerInfo>,
}

#[tauri::command]
pub async fn p2p_status(state: State<'_, AppState>) -> Result<DevicesStatus> {
    let node = state.p2p.lock().await.clone();
    let store = store(&state);
    let me = node.as_ref().map(|n| n.id());
    Ok(DevicesStatus {
        peers: store.peers(me.as_deref().unwrap_or_default())?,
        name: store.device_name()?,
        net: NetConfig::load(&state.db())?,
        node_id: me,
    })
}

#[derive(Serialize)]
pub struct InviteView {
    ticket: String,
    expires_at: i64,
    /// The ticket as a QR code (SVG markup, currentColor on transparent).
    qr_svg: String,
}

#[tauri::command]
pub async fn p2p_create_invite(app: AppHandle) -> Result<InviteView> {
    let invite = ensure_node(&app).await?.create_invite()?;
    Ok(InviteView { qr_svg: qr_svg(&invite.ticket)?, ticket: invite.ticket, expires_at: invite.expires_at })
}

pub(super) fn qr_svg(text: &str) -> anyhow::Result<String> {
    use qrcode::{render::svg, EcLevel, QrCode};
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L)?;
    Ok(code
        .render::<svg::Color>()
        .quiet_zone(true)
        .dark_color(svg::Color("currentColor"))
        .light_color(svg::Color("transparent"))
        .build())
}

#[tauri::command]
pub async fn p2p_pair(app: AppHandle, ticket: String) -> Result<String> {
    let node = ensure_node(&app).await?;
    let name = node.pair(&ticket).await?;
    let _ = app.emit("p2p-synced", SyncReport::default());
    Ok(name)
}

#[tauri::command]
pub async fn p2p_sync_now(state: State<'_, AppState>) -> Result<Option<SyncReport>> {
    let node = state.p2p.lock().await.clone();
    match node {
        Some(node) => Ok(Some(node.sync_all().await?)),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn p2p_revoke(state: State<'_, AppState>, node_id: String) -> Result<()> {
    store(&state).revoke_peer(&node_id)?;
    if let Some(node) = state.p2p.lock().await.as_ref() {
        node.wake();
    }
    Ok(())
}

#[tauri::command]
pub fn p2p_set_device_name(state: State<'_, AppState>, name: String) -> Result<()> {
    store(&state).set_device_name(&name)?;
    Ok(())
}

/// Save network settings and restart the node (if running) so they take effect.
#[tauri::command]
pub async fn p2p_set_net(app: AppHandle, net: NetConfig) -> Result<()> {
    let state = app.state::<AppState>();
    net.save(&state.db())?;
    let old = state.p2p.lock().await.take();
    if let Some(old) = old {
        old.shutdown().await;
        ensure_node(&app).await?;
    }
    Ok(())
}
