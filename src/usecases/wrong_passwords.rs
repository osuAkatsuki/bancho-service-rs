use crate::common::context::Context;
use crate::common::error::ServiceResult;
use crate::repositories::{ip_logs, wrong_passwords};
use std::net::IpAddr;

const LIMIT_PER_ADDRESS: u64 = 20;
const LIMIT_PER_KNOWN_ADDRESS: u64 = 100;

/// Has to be asked before checking a password.
/// Addresses the account was used from before can guess more, so that somebody else in
/// a shared network can't easily lock its players out.
pub async fn may_try<C: Context>(
    ctx: &C,
    ip_addr: IpAddr,
    user_id: Option<i64>,
) -> ServiceResult<bool> {
    let wrong_passwords = wrong_passwords::count(ctx, ip_addr).await?;
    if wrong_passwords < LIMIT_PER_ADDRESS {
        return Ok(true);
    }
    match user_id {
        Some(user_id) if wrong_passwords < LIMIT_PER_KNOWN_ADDRESS => {
            Ok(ip_logs::exists(ctx, user_id, ip_addr).await?)
        }
        _ => Ok(false),
    }
}
