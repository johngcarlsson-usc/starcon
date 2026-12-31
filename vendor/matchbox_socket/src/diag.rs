//! starcon patch: what every peer link is doing, so the game's lobby can
//! show it. Upstream only reports a peer once it is fully connected; a
//! link that never gets there is invisible.
use matchbox_protocol::PeerId;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// One remote peer's link, from the first signal on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerLink {
    /// We joined after this peer (they made the offer).
    pub we_joined_later: bool,
    /// Every data channel is open.
    pub open: bool,
    /// The browser's ICE state ("new", "checking", "failed", ...).
    pub ice: String,
}

/// Snapshot of the current socket.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diag {
    /// The signaling server answered.
    pub signaling_up: bool,
    /// The signaling server was reached and then lost.
    pub signaling_lost: bool,
    /// Links by peer.
    pub peers: BTreeMap<PeerId, PeerLink>,
}

static STATE: Mutex<(u32, Option<Diag>)> = Mutex::new((0, None));

/// Forget everything: call before opening a new socket. Late events from
/// older sockets are ignored from here on.
pub fn reset() {
    let mut s = STATE.lock().unwrap();
    s.0 = s.0.wrapping_add(1);
    s.1 = Some(Diag::default());
}

/// The current state.
pub fn snapshot() -> Diag {
    STATE.lock().unwrap().1.clone().unwrap_or_default()
}

/// Which socket is current (see [`reset`]).
pub(crate) fn generation() -> u32 {
    STATE.lock().unwrap().0
}

pub(crate) fn update(generation: u32, f: impl FnOnce(&mut Diag)) {
    let mut s = STATE.lock().unwrap();
    if s.0 == generation {
        f(s.1.get_or_insert_with(Diag::default));
    }
}
