use crate::common::context::{Context, PoolContext};
use std::net::IpAddr;

pub async fn create<C: Context>(ctx: &C, user_id: i64, ip_addr: IpAddr) -> sqlx::Result<()> {
    const QUERY: &str = const_str::concat!(
        "INSERT INTO ip_user (userid, ip, occurencies, last_used_at) VALUES (?, ?, 1, CURRENT_TIMESTAMP) ",
        "ON DUPLICATE KEY UPDATE occurencies = occurencies + 1, last_used_at = CURRENT_TIMESTAMP",
    );
    sqlx::query(QUERY)
        .bind(user_id)
        .bind(ip_addr.to_string())
        .execute(ctx.db())
        .await?;
    Ok(())
}

/// Whether the user has logged in from the address before.
pub async fn exists<C: Context>(ctx: &C, user_id: i64, ip_addr: IpAddr) -> sqlx::Result<bool> {
    const QUERY: &str = "SELECT EXISTS(SELECT 1 FROM ip_user WHERE userid = ? AND ip = ?)";
    sqlx::query_scalar(QUERY)
        .bind(user_id)
        .bind(ip_addr.to_string())
        .fetch_one(ctx.db())
        .await
}
