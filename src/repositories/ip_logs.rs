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

/// The addresses the user has logged in from.
pub async fn fetch_ip_addresses<C: Context>(ctx: &C, user_id: i64) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar("SELECT ip FROM ip_user WHERE userid = ?")
        .bind(user_id)
        .fetch_all(ctx.db())
        .await
}
