use crate::common::context::{Context, PoolContext};
use crate::entities::dan_attempts::PausableBreak;

/// Whether a beatmap is a course for a dan that the player can still earn. Some dans can only be given by staff, and a
/// dan that was given can be earned too. A clear counts for as long as its score exists.
pub async fn can_earn_with_course<C: Context>(
    ctx: &C,
    user_id: i64,
    beatmap_md5: &str,
    has_score_v2: bool,
) -> sqlx::Result<bool> {
    const QUERY: &str = "SELECT EXISTS (
            SELECT 1
            FROM dans
            WHERE dans.beatmap_md5 = ?
            AND dans.min_accuracy IS NOT NULL
            AND dans.needs_score_v2 = ?
            AND NOT EXISTS (
                SELECT 1
                FROM dan_clears
                INNER JOIN scores ON scores.id = dan_clears.score_id
                WHERE dan_clears.user_id = ? AND dan_clears.dan_id = dans.id
            )
        )";
    sqlx::query_scalar(QUERY)
        .bind(beatmap_md5)
        .bind(has_score_v2)
        .bind(user_id)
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
