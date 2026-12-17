//! Builds a snapshot on the user's storage provider and records the anchor.

use std::collections::HashSet;
use std::sync::Arc;

use crate::anchors;
use crate::ctx::Ctx;
use crate::error::{fail, Error, Result};
use crate::model::{
    AnchorEntry, FileIdentity, GameId, RemoteGameSnapshot, SnapshotFile, SnapshotVariant,
};
use crate::snapshot::{aggregate_hash, LocalSnapshot};

pub const MAX_SNAPSHOT_FILE_COUNT: usize = 500;
pub const MAX_SNAPSHOT_SIZE_BYTES: u64 = 2_147_483_647;

#[derive(Clone, Debug)]
pub struct UploadProgress {
    pub completed_files: u64,
    pub total_files: u64,
    pub completed_bytes: u64,
    pub total_bytes: u64,
    pub current_file: Option<String>,
}

pub type ProgressFn = Arc<dyn Fn(UploadProgress) + Send + Sync>;

#[derive(Clone, Default)]
pub struct CreateOptions {
    pub base_version: u64,
    pub expected_snapshot_id: Option<String>,
    pub variants: Option<Vec<SnapshotVariant>>,
    pub files: Option<Vec<SnapshotFile>>,
    pub custom_path_raw_paths: Option<Vec<String>>,
    pub aggregate_hash: Option<String>,
    pub unresolved_remote_entry_ids: Vec<String>,
    /// Don't record the anchor.
    pub skip_anchor: bool,
}

pub fn assert_within_limits(files: &[SnapshotFile]) -> Result<()> {
    if files.len() > MAX_SNAPSHOT_FILE_COUNT {
        return fail("cloud_save_too_many_files");
    }
    let mut total = 0u64;
    for file in files {
        total += file.size_bytes;
        if total > MAX_SNAPSHOT_SIZE_BYTES {
            return fail("cloud_save_snapshot_too_large");
        }
    }
    Ok(())
}

/// `assert_environment` runs before and after the storage write.
pub fn create_remote_snapshot(
    ctx: &Ctx,
    game: &GameId,
    local: &LocalSnapshot,
    on_progress: Option<&ProgressFn>,
    options: &CreateOptions,
    assert_environment: Option<&dyn Fn() -> Result<()>>,
) -> Result<RemoteGameSnapshot> {
    if hydra_core::dry_run::skip_cloud_save(&format!(
        "snapshot upload of {}:{}",
        game.shop, game.object_id
    )) {
        return Err(Error::new(hydra_core::dry_run::CLOUD_SAVE_DRY_RUN_ERROR));
    }
    let variants = options
        .variants
        .clone()
        .unwrap_or_else(|| local.variants.clone());
    let files = options.files.clone().unwrap_or_else(|| local.files.clone());
    assert_within_limits(&files)?;
    // A disc-based emulator: only the catalogue's titles go up.
    if let Some(identity) =
        crate::emulator_disc_identity::assert_disc_identity(ctx.game(game).as_ref())?
    {
        let custom_context = crate::custom_path::context_from_path_context(&local.path_context);
        let bindings = crate::custom_path_store::bindings(ctx, game, &custom_context)?;
        identity.assert_snapshot_files(&files, &bindings.ready)?;
    }
    let custom = options
        .custom_path_raw_paths
        .clone()
        .unwrap_or_else(|| local.custom_path_raw_paths.clone());
    let expected_hash = match &options.aggregate_hash {
        Some(hash) => hash.clone(),
        None => aggregate_hash(&variants, &files)?,
    };
    let check_environment = || assert_environment.map_or(Ok(()), |f| f());

    check_environment()?;
    let committed =
        ctx.provider()?
            .create_snapshot(game, local, &variants, &files, &custom, on_progress)?;
    check_environment()?;

    let total: u64 = files.iter().map(|f| f.size_bytes).sum();
    if committed.version != options.base_version + 1
        || options
            .expected_snapshot_id
            .as_ref()
            .is_some_and(|id| &committed.id != id)
        || committed.file_count != files.len() as u64
        || committed.total_size_bytes != total
        || committed.aggregate_hash != expected_hash
    {
        return fail("Committed Cloud Save snapshot is inconsistent");
    }

    if !options.skip_anchor {
        let keys: HashSet<String> = files.iter().map(|f| f.file_key()).collect();
        anchors::save(
            ctx,
            game,
            &local.environment_id,
            anchors::new_anchor(
                &local.environment_id,
                &committed.id,
                committed.version,
                &committed.aggregate_hash,
                files.iter().map(AnchorEntry::from).collect(),
                options
                    .unresolved_remote_entry_ids
                    .iter()
                    .filter(|id| keys.contains(*id))
                    .cloned()
                    .collect(),
            ),
        )?;
    }
    Ok(committed)
}
