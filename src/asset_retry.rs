//! Retries asset loads that failed for a transient reason.
//!
//! Bevy never retries a failed load, so one dropped or throttled request
//! (GitHub Pages answers bursts of fetches with HTTP 429, and mobile
//! connections drop requests) left that sprite or sound missing for the
//! whole session. This listens for every failed load and calls
//! `AssetServer::reload` on its path with exponential backoff
//! (0.5 s, 1 s, 2 s, ... up to `MAX_ATTEMPTS`). A plain 404 is not
//! retried: some optional art is probed on purpose and doesn't exist.
//!
//! Render/asset side only: it never touches the simulation, so wall-clock
//! time is fine here.

use bevy::asset::io::AssetReaderError;
use bevy::asset::{AssetLoadError, AssetPath, UntypedAssetLoadFailedEvent};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

const MAX_ATTEMPTS: u32 = 6;
const FIRST_DELAY_S: f32 = 0.5;

#[derive(Resource, Default)]
struct PendingRetries {
    /// Path -> (attempts made so far, time of the next attempt).
    by_path: HashMap<AssetPath<'static>, (u32, f32)>,
}

pub struct AssetRetryPlugin;

impl Plugin for AssetRetryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PendingRetries>().add_systems(Update, (note_failures, retry_due).chain());
    }
}

fn transient(err: &AssetLoadError) -> bool {
    !matches!(err, AssetLoadError::AssetReaderError(AssetReaderError::NotFound(_)))
        && !matches!(err, AssetLoadError::AssetReaderError(AssetReaderError::HttpError(404)))
}

fn note_failures(
    mut failed: MessageReader<UntypedAssetLoadFailedEvent>,
    mut pending: ResMut<PendingRetries>,
    time: Res<Time<Real>>,
) {
    let now = time.elapsed_secs();
    for ev in failed.read() {
        if !transient(&ev.error) {
            continue;
        }
        let entry = pending.by_path.entry(ev.path.clone()).or_insert((0, now));
        if entry.0 >= MAX_ATTEMPTS {
            warn!("asset {} still failing after {} retries: {}", ev.path, entry.0, ev.error);
            pending.by_path.remove(&ev.path);
            continue;
        }
        entry.1 = now + FIRST_DELAY_S * 2f32.powi(entry.0 as i32);
    }
}

fn retry_due(mut pending: ResMut<PendingRetries>, server: Res<AssetServer>, time: Res<Time<Real>>) {
    let now = time.elapsed_secs();
    for (path, (attempts, at)) in pending.by_path.iter_mut() {
        if *at <= now {
            *attempts += 1;
            // Parked until the result comes back: a new failure re-arms it.
            *at = f32::INFINITY;
            info!("retrying asset {path} (attempt {attempts})");
            server.reload(path.clone());
        }
    }
    // Forget paths that have loaded since.
    pending.by_path.retain(|path, (_, at)| {
        !at.is_infinite()
            || !server.get_path_id(path).is_some_and(|id| matches!(server.get_load_state(id), Some(bevy::asset::LoadState::Loaded)))
    });
}
