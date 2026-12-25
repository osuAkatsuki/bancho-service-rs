use crate::adapters::performance_service::{PerformanceRequest, calculate_pp};
use crate::common::context::Context;
use crate::common::error::{AppError, ServiceResult};
use crate::entities::gamemodes::{CustomGamemode, Gamemode};
use crate::models::scores::{LastUserScore, ScoreStatus};
use crate::repositories::{scores, users};

pub async fn fetch_last_user_score<C: Context>(
    ctx: &C,
    user_id: i64,
) -> ServiceResult<LastUserScore> {
    let mut last_scores = Vec::new();
    for custom_mode in CustomGamemode::all() {
        last_scores.extend(scores::fetch_last_user_score(ctx, user_id, custom_mode).await?);
    }

    last_scores
        .into_iter()
        .max_by_key(|score| score.time)
        .map(LastUserScore::from)
        .ok_or(AppError::ScoresNotFound)
}

/// What the play would give without its misses and combo breaks. Not for plays that were quit: their accuracy can be
/// that of a few notes.
pub async fn fetch_full_combo_pp(score: &LastUserScore) -> ServiceResult<Option<f32>> {
    if score.status == ScoreStatus::Quit || score.is_full_combo() {
        return Ok(None);
    }

    let request = PerformanceRequest {
        beatmap_id: score.beatmap_id,
        beatmap_md5: score.beatmap_md5.clone(),
        mode: score.mode as _,
        mods: score.mods.bits(),
        max_combo: score.beatmap_max_combo,
        accuracy: score.accuracy,
        miss_count: 0,
    };
    let results = calculate_pp(&[request]).await?;
    Ok(results.first().map(|result| result.pp))
}

pub async fn overwrite_best_score_with_last_score<C: Context>(
    ctx: &C,
    user_id: i64,
) -> ServiceResult<()> {
    let last_score = fetch_last_user_score(ctx, user_id).await?;
    if last_score.status == ScoreStatus::RankedScore {
        return Ok(());
    } else if last_score.status != ScoreStatus::Passed {
        return Ok(());
    }

    let game_mode = Gamemode::from_mode_and_mods(last_score.mode, last_score.mods);
    let custom_gamemode = game_mode.custom_gamemode();

    let best_score =
        scores::fetch_best_user_score_on_map(ctx, user_id, &last_score.beatmap_md5, game_mode)
            .await?;
    match best_score {
        Some(best_score) if best_score.score_id != last_score.score_id => {
            scores::overwrite_best(
                ctx,
                last_score.score_id,
                best_score.score_id,
                custom_gamemode,
            )
            .await?;
            users::request_repair(ctx, user_id).await?;
        }
        _ => (),
    }
    Ok(())
}
