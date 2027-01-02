use crate::common::context::{Context, PoolContext};
use crate::entities::beatmaps::Beatmap;

const READ_FIELDS: &str = r#"beatmap_id, beatmapset_id, beatmap_md5,
song_name, file_name, ar, od, mode, max_combo,
total_length, CAST(ROUND(bpm) AS SIGNED) AS bpm, ranked, latest_update, ranked_status_freezed,
playcount, passcount, rating, bancho_ranked_status"#;

pub async fn fetch_by_id<C: Context>(ctx: &C, map_id: i32) -> sqlx::Result<Beatmap> {
    const QUERY: &str = const_str::concat!(
        "SELECT ",
        READ_FIELDS,
        " FROM beatmaps WHERE beatmap_id = ?",
    );
    let row = sqlx::query_as(QUERY)
        .bind(map_id)
        .fetch_one(ctx.db())
        .await?;
    Ok(row)
}

pub async fn fetch_by_set_id<C: Context>(ctx: &C, set_id: i32) -> sqlx::Result<Vec<Beatmap>> {
    const QUERY: &str = const_str::concat!(
        "SELECT ",
        READ_FIELDS,
        " FROM beatmaps WHERE beatmapset_id = ?",
    );
    let rows = sqlx::query_as(QUERY)
        .bind(set_id)
        .fetch_all(ctx.db())
        .await?;
    Ok(rows)
}

/// Changes the status of a difficulty, and records that `user_id` did.
pub async fn update_map_ranked_status<C: Context>(
    ctx: &C,
    map_id: i32,
    new_status: i8,
    user_id: i64,
) -> sqlx::Result<()> {
    let mut transaction = ctx.db().begin().await?;
    sqlx::query(
        "INSERT INTO beatmap_status_changes (beatmap_id, user_id, previous_status, status)
        SELECT beatmap_id, ?, ranked, ? FROM beatmaps WHERE beatmap_id = ? AND ranked != ? FOR UPDATE",
    )
    .bind(user_id)
    .bind(new_status)
    .bind(map_id)
    .bind(new_status)
    .execute(&mut *transaction)
    .await?;
    sqlx::query("UPDATE beatmaps SET ranked = ?, ranked_status_freezed = 1 WHERE beatmap_id = ?")
        .bind(new_status)
        .bind(map_id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await
}

/// Changes the status of all difficulties of a set, and records that `user_id` did, for those that had another one.
pub async fn update_set_ranked_status<C: Context>(
    ctx: &C,
    set_id: i32,
    new_status: i8,
    user_id: i64,
) -> sqlx::Result<()> {
    let mut transaction = ctx.db().begin().await?;
    sqlx::query(
        "INSERT INTO beatmap_status_changes (beatmap_id, user_id, previous_status, status)
        SELECT beatmap_id, ?, ranked, ? FROM beatmaps WHERE beatmapset_id = ? AND ranked != ? FOR UPDATE",
    )
    .bind(user_id)
    .bind(new_status)
    .bind(set_id)
    .bind(new_status)
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "UPDATE beatmaps SET ranked = ?, ranked_status_freezed = 1 WHERE beatmapset_id = ?",
    )
    .bind(new_status)
    .bind(set_id)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await
}
