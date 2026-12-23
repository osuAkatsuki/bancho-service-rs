use crate::common::context::{Context, PoolContext};
use crate::entities::gamemodes::{CustomGamemode, Gamemode};
use crate::entities::stats::Stats;
use bancho_protocol::structures::Mode;
use redis::AsyncCommands;

const TABLE_NAME: &str = "user_stats";
const READ_FIELDS: &str = r#"
user_id, mode, ranked_score, total_score, playcount, replays_watched,
total_hits, level, avg_accuracy, pp, playtime, xh_count, x_count, sh_count,
s_count, a_count, b_count, c_count, d_count, max_combo, latest_pp_awarded"#;

pub async fn fetch_one<C: Context>(ctx: &C, user_id: i64, mode: Gamemode) -> sqlx::Result<Stats> {
    const QUERY: &str = const_str::concat!(
        "SELECT ",
        READ_FIELDS,
        " FROM ",
        TABLE_NAME,
        " WHERE user_id = ? AND mode = ?"
    );
    sqlx::query_as(QUERY)
        .bind(user_id)
        .bind(mode as i16)
        .fetch_one(ctx.db())
        .await
}

const BOARDS: [&'static str; 3] = ["leaderboard", "relaxboard", "autoboard"];
const MODES_STR: [&'static str; 4] = ["std", "taiko", "ctb", "mania"];

fn make_key(mode: Mode, custom_gamemode: CustomGamemode) -> String {
    let board = BOARDS[custom_gamemode as usize];
    let mode = MODES_STR[mode as usize];
    format!("ripple:{board}:{mode}")
}

pub async fn fetch_global_rank<C: Context>(
    ctx: &C,
    user_id: i64,
    mode: Gamemode,
) -> anyhow::Result<Option<usize>> {
    let key = make_key(mode.as_bancho(), mode.custom_gamemode());
    let mut redis = ctx.redis().await?;
    Ok(redis.zrevrank(key, user_id).await?)
}
