use crate::common::context::{Context, PoolContext};
use crate::common::redis_json::Json;
use crate::entities::dan_attempts::{DanWatch, FinishedDanAttempt};
use redis::AsyncCommands;
use uuid::Uuid;

/// Every bundle of frames renews it, so it only has to outlast loading the course and pausing between its songs.
const WATCH_TTL_SECS: u64 = 6 * 60 * 60;

/// Score-service asks within seconds of the submission.
const FINISHED_TTL_SECS: u64 = 10 * 60;

fn make_watch_key(session_id: Uuid) -> String {
    format!("akatsuki:bancho:sessions:{session_id}:dan_watch")
}

fn make_finished_key(user_id: i64, beatmap_md5: &str) -> String {
    format!("akatsuki:bancho:finished_dan_attempts:{user_id}:{beatmap_md5}")
}

pub async fn fetch_watch<C: Context>(
    ctx: &C,
    session_id: Uuid,
) -> anyhow::Result<Option<DanWatch>> {
    let mut redis = ctx.redis().await?;
    let watch: Option<Json<DanWatch>> = redis.get(make_watch_key(session_id)).await?;
    Ok(watch.map(Json::into_inner))
}

pub async fn set_watch<C: Context>(
    ctx: &C,
    session_id: Uuid,
    watch: &DanWatch,
) -> anyhow::Result<()> {
    let mut redis = ctx.redis().await?;
    Ok(redis
        .set_ex(make_watch_key(session_id), Json(watch), WATCH_TTL_SECS)
        .await?)
}

/// Returns whether the session was watched.
pub async fn remove_watch<C: Context>(ctx: &C, session_id: Uuid) -> anyhow::Result<bool> {
    let mut redis = ctx.redis().await?;
    Ok(redis.del(make_watch_key(session_id)).await?)
}

pub async fn set_finished<C: Context>(
    ctx: &C,
    user_id: i64,
    beatmap_md5: &str,
    finished: &FinishedDanAttempt,
) -> anyhow::Result<()> {
    let mut redis = ctx.redis().await?;
    let key = make_finished_key(user_id, beatmap_md5);
    Ok(redis.set_ex(key, Json(finished), FINISHED_TTL_SECS).await?)
}

pub async fn fetch_finished<C: Context>(
    ctx: &C,
    user_id: i64,
    beatmap_md5: &str,
) -> anyhow::Result<Option<FinishedDanAttempt>> {
    let mut redis = ctx.redis().await?;
    let key = make_finished_key(user_id, beatmap_md5);
    let finished: Option<Json<FinishedDanAttempt>> = redis.get(key).await?;
    Ok(finished.map(Json::into_inner))
}
