use crate::common::context::{Context, PoolContext};
use crate::entities::gamemodes::{CustomGamemode, Gamemode};
use crate::entities::scores::{LastUserScore, MinimalScore};

pub async fn fetch_last_user_score<C: Context>(
    ctx: &C,
    user_id: i64,
    custom_gamemode: CustomGamemode,
) -> sqlx::Result<Option<LastUserScore>> {
    let table_name = custom_gamemode.scores_table();
    let query = format!(
        r#"
            SELECT s.id, s.userid, s.play_mode, s.mods,
            s.score, s.pp, s.max_combo, s.accuracy, s.time, s.completed,
            s.300_count, s.100_count, s.50_count, s.misses_count, b.beatmap_id,
            b.beatmapset_id, b.beatmap_md5, b.song_name,
            b.max_combo AS beatmap_max_combo
            FROM {table_name} s
            INNER JOIN beatmaps b USING(beatmap_md5)
            WHERE s.userid = ?
            ORDER BY time DESC
            LIMIT 1
        "#
    );
    sqlx::query_as(&query)
        .bind(user_id)
        .fetch_optional(ctx.db())
        .await
}

pub async fn fetch_best_user_score_on_map<C: Context>(
    ctx: &C,
    user_id: i64,
    beatmap_md5: &str,
    gamemode: Gamemode,
) -> sqlx::Result<Option<MinimalScore>> {
    let table_name = gamemode.custom_gamemode().scores_table();
    let mode = gamemode.as_bancho();
    let query = format!(
        r#"
            SELECT s.id, s.userid, s.play_mode, s.score, s.pp,
            s.time, s.beatmap_md5 FROM {table_name} s
            WHERE s.userid = ?
            AND s.beatmap_md5 = ?
            AND s.play_mode = ?
            AND s.completed = 3
            LIMIT 1
        "#
    );
    sqlx::query_as(&query)
        .bind(user_id)
        .bind(beatmap_md5)
        .bind(mode as u8)
        .fetch_optional(ctx.db())
        .await
}

/// Makes a play the user's best on its beatmap in place of `previous_best_id`, and marks that they
/// chose it, so that recalculations don't give the best back to an earlier play with more pp.
pub async fn overwrite_best<C: Context>(
    ctx: &C,
    score_id: i64,
    previous_best_id: i64,
    custom_gamemode: CustomGamemode,
) -> sqlx::Result<()> {
    let table_name = custom_gamemode.scores_table();
    let mut transaction = ctx.db().begin().await?;
    sqlx::query(&format!(
        "UPDATE {table_name} SET completed = 2 WHERE id = ?"
    ))
    .bind(previous_best_id)
    .execute(&mut *transaction)
    .await?;
    sqlx::query(&format!(
        "UPDATE {table_name} SET completed = 3, is_overwrite = 1 WHERE id = ?"
    ))
    .bind(score_id)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await
}
