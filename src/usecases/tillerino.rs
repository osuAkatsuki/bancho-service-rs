use crate::adapters::beatmaps_service;
use crate::common::context::Context;
use crate::common::error::{ServiceResult, unexpected};
use crate::entities::tillerino::NowPlayingState;
use crate::models::scores::LastUserScore;
use crate::models::tillerino::NowPlayingMessage;
use crate::repositories::tillerino;
use uuid::Uuid;

pub async fn save_np<C: Context>(
    ctx: &C,
    session_id: Uuid,
    np: NowPlayingMessage<'_>,
) -> ServiceResult<NowPlayingState> {
    let beatmap = beatmaps_service::fetch_by_id(np.beatmap_id).await?;
    let mode = if beatmap.mode != 0 {
        beatmap.mode
    } else {
        np.mode as _
    };
    let last_np = NowPlayingState {
        beatmap_id: np.beatmap_id,
        beatmap_set_id: beatmap.beatmapset_id,
        beatmap_md5: beatmap.beatmap_md5,
        beatmap_song_name: beatmap.song_name,
        beatmap_max_combo: beatmap.max_combo,
        mode: mode,
        mods: np.mods.bits(),
    };
    save(ctx, session_id, last_np).await
}

pub async fn save_play<C: Context>(
    ctx: &C,
    session_id: Uuid,
    score: LastUserScore,
) -> ServiceResult<NowPlayingState> {
    let last_np = NowPlayingState {
        beatmap_id: score.beatmap_id,
        beatmap_set_id: score.beatmap_set_id,
        beatmap_md5: score.beatmap_md5,
        beatmap_song_name: score.song_name,
        beatmap_max_combo: score.beatmap_max_combo,
        mode: score.mode as _,
        mods: score.mods.bits(),
    };
    save(ctx, session_id, last_np).await
}

async fn save<C: Context>(
    ctx: &C,
    session_id: Uuid,
    last_np: NowPlayingState,
) -> ServiceResult<NowPlayingState> {
    match tillerino::save_np(ctx, session_id, last_np).await {
        Ok(last_np) => Ok(last_np),
        Err(e) => unexpected(e),
    }
}

pub async fn fetch_last_np<C: Context>(
    ctx: &C,
    session_id: Uuid,
) -> ServiceResult<Option<NowPlayingState>> {
    match tillerino::fetch_last_np(ctx, session_id).await {
        Ok(last_np) => Ok(last_np),
        Err(e) => unexpected(e),
    }
}
