use crate::common::context::{Context, PoolContext};
use crate::entities::dan_attempts::PausableBreak;

/// Whether a beatmap is a course that players can earn a dan with. Some dans can only be given by staff.
pub async fn is_earnable_course<C: Context>(ctx: &C, beatmap_md5: &str) -> sqlx::Result<bool> {
    const QUERY: &str =
        "SELECT EXISTS (SELECT 1 FROM dans WHERE beatmap_md5 = ? AND min_accuracy IS NOT NULL)";
    sqlx::query_scalar(QUERY)
        .bind(beatmap_md5)
        .fetch_one(ctx.db())
        .await
}

/// The breaks between the songs of a course, if its author allows pausing in them.
pub async fn fetch_pausable_breaks<C: Context>(
    ctx: &C,
    beatmap_md5: &str,
) -> sqlx::Result<Vec<PausableBreak>> {
    const QUERY: &str = "SELECT dan_pausable_breaks.start_ms, dan_pausable_breaks.end_ms
        FROM dan_pausable_breaks
        INNER JOIN dans ON dans.id = dan_pausable_breaks.dan_id
        WHERE dans.beatmap_md5 = ?";
    sqlx::query_as(QUERY)
        .bind(beatmap_md5)
        .fetch_all(ctx.db())
        .await
}
