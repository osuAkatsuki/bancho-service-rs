use crate::common::context::{Context, PoolContext};
use redis::AsyncCommands;

const WINDOW_SECS: i64 = 60 * 60;

/// Adds the fingerprint of a password to a key.
/// Returns whether it wasn't there yet, and how many there are.
pub async fn add<C: Context>(ctx: &C, key: &str, fingerprint: &str) -> anyhow::Result<(bool, u64)> {
    let mut redis = ctx.redis().await?;
    Ok(redis::pipe()
        .atomic()
        .sadd(key, fingerprint)
        .cmd("EXPIRE")
        .arg(key)
        .arg(WINDOW_SECS)
        .arg("NX")
        .ignore()
        .scard(key)
        .query_async(&mut *redis)
        .await?)
}

pub async fn remove<C: Context>(ctx: &C, key: &str, fingerprint: &str) -> anyhow::Result<()> {
    let mut redis = ctx.redis().await?;
    Ok(redis.srem(key, fingerprint).await?)
}
