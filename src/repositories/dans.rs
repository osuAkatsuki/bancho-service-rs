use crate::common::context::{Context, PoolContext};

/// Whether a beatmap is a course that players can earn a dan with. Some dans can only be given by staff.
pub async fn is_earnable_course<C: Context>(ctx: &C, beatmap_md5: &str) -> sqlx::Result<bool> {
    const QUERY: &str =
        "SELECT EXISTS (SELECT 1 FROM dans WHERE beatmap_md5 = ? AND min_accuracy IS NOT NULL)";
    sqlx::query_scalar(QUERY)
        .bind(beatmap_md5)
        .fetch_one(ctx.db())
        .await
}
