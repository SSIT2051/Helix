//! The active snapshot and its restore manifest, read from the user's
//! storage provider instead of the Hydra API.

use crate::ctx::Ctx;
use crate::error::{fail, Result};
use crate::model::{GameId, RemoteSnapshotSummary, RestoreManifest, SnapshotRef};
use crate::snapshot::aggregate_hash;

/// The game's active snapshot (at most one: the newest version).
pub fn list_snapshots(ctx: &Ctx, game: &GameId) -> Result<Vec<RemoteSnapshotSummary>> {
    ctx.provider()?.list_snapshots(game)
}

/// The restore manifest for `snapshot`, checked against its summary.
pub fn restore_manifest(ctx: &Ctx, snapshot: &SnapshotRef) -> Result<RestoreManifest> {
    let manifest = ctx.provider()?.restore_manifest(&snapshot.id)?;
    let total: u64 = manifest.files.iter().map(|f| f.size_bytes).sum();
    if manifest.snapshot.id != snapshot.id
        || manifest.snapshot.version != snapshot.version
        || manifest.files.len() as u64 != snapshot.file_count
        || total != snapshot.total_size_bytes
        || aggregate_hash(&manifest.variants, &manifest.files)? != snapshot.aggregate_hash
    {
        return fail("Restore manifest does not match its snapshot summary");
    }
    Ok(manifest)
}
