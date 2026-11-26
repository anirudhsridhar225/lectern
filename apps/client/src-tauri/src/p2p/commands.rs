//! Tauri commands for Settings → Devices. The node starts lazily: on launch only if this
//! device has paired before (counting devices it has since removed, so one that was offline
//! when it was removed hears so when it next dials; the cost is a listening node on a
//! device with no one left to sync with), otherwise the first time the user opens pairing.
//! Until then Lectern opens no sockets and publishes nothing.
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use super::{CodeSession, NearbyDevice, Node, PeerInfo, Store, SyncReport};
use crate::{error::Result, state::AppState};

fn store(state: &AppState) -> Arc<Store> {
    Arc::new(Store::new(
        state.db.clone(),
        state.books_dir.clone(),
        state.device_id.clone(),
        Arc::new(crate::secrets::OsSecrets),
    ))
}

/// The running node, starting it if needed. It only listens: it syncs when the user
/// taps Sync, after pairing, or when a paired device that just synced pokes it.
pub async fn ensure_node(app: &AppHandle) -> anyhow::Result<Arc<Node>> {
    let state = app.state::<AppState>();
    let mut slot = state.p2p.lock().await;
    if let Some(node) = slot.as_ref() {
        return Ok(node.clone());
    }
    let node = Node::spawn(store(&state)).await?;
    // Pulls that another device started: refresh the UI if anything arrived.
    let mut synced = node.sync_events();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        use tokio::sync::broadcast::error::RecvError;
        loop {
            match synced.recv().await {
                Ok(report) => {
                    let _ = handle.emit("p2p-synced", report);
                }
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            }
        }
    });
    // Code pairing: prompts ("does this code match?") and results, for both roles.
    let mut events = node.pair_events();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        use tokio::sync::broadcast::error::RecvError;
        loop {
            match events.recv().await {
                Ok(event) => {
                    let done =
                        matches!(event, super::PairEvent::Done { error: None, .. } | super::PairEvent::Joined { .. });
                    let _ = handle.emit("p2p-pair", event);
                    if done {
                        let _ = handle.emit("p2p-synced", SyncReport::default());
                    }
                }
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            }
        }
    });
    *slot = Some(node.clone());
    Ok(node)
}

/// Start P2P at launch if this device has been paired before.
pub async fn start_if_paired(app: AppHandle) {
    // Counts devices this one removed too: the node has to be up to tell one that was
    // offline at the time, when it next dials, that it was removed.
    let paired = store(&app.state::<AppState>()).has_any_pairing().unwrap_or_else(|e| {
        eprintln!("p2p: reading pairings: {e:#}");
        false
    });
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
pub async fn p2p_sync_now(app: AppHandle) -> Result<Option<SyncReport>> {
    let paired = store(&app.state::<AppState>()).has_peers()?;
    if !paired {
        return Ok(None);
    }
    // Start the node if it isn't running (it can fail at launch, e.g. a denied keychain
    // prompt). Its error goes to the user instead of a "Synced" that synced nothing, and
    // every tap retries.
    let node = ensure_node(&app).await?;
    Ok(Some(node.sync_now().await?))
}

/// Remove a device: unpairs this device and that one only (see `Node::remove_peer`).
#[tauri::command]
pub async fn p2p_revoke(app: AppHandle, node_id: String) -> Result<()> {
    match ensure_node(&app).await {
        Ok(node) => node.remove_peer(&node_id)?,
        // Removed all the same; that device hears at its own next sync.
        Err(e) => {
            eprintln!("p2p: failed to start: {e:#}");
            store(&app.state::<AppState>()).remove_peer(&node_id)?
        }
    }
    Ok(())
}

#[tauri::command]
pub fn p2p_set_device_name(state: State<'_, AppState>, name: String) -> Result<()> {
    store(&state).set_device_name(&name)?;
    Ok(())
}

/// Accept code pairing and show this device under "Nearby" on other devices on the
/// network. On while "Pair a device" is open.
#[tauri::command]
pub async fn p2p_set_pairing_open(app: AppHandle, open: bool) -> Result<()> {
    let state = app.state::<AppState>();
    let node = if open { Some(ensure_node(&app).await?) } else { state.p2p.lock().await.clone() };
    if let Some(node) = node {
        node.set_pairing_open(open)?;
    }
    Ok(())
}

/// Devices on this network that have "Pair a device" open. Starts P2P if needed.
#[tauri::command]
pub async fn p2p_nearby(app: AppHandle) -> Result<Vec<NearbyDevice>> {
    Ok(ensure_node(&app).await?.nearby())
}

/// Start pairing with a nearby device; returns the code to compare. The outcome arrives
/// as a `p2p-pair` event (`type: "done"`).
#[tauri::command]
pub async fn p2p_pair_nearby(app: AppHandle, node_id: String) -> Result<CodeSession> {
    Ok(ensure_node(&app).await?.pair_nearby(&node_id).await?)
}

/// The user's answer to "do the codes match?" for `session`.
#[tauri::command]
pub async fn p2p_pair_decide(state: State<'_, AppState>, session: u64, accept: bool) -> Result<bool> {
    let node = state.p2p.lock().await.clone();
    Ok(node.is_some_and(|n| n.decide_pairing(session, accept)))
}
