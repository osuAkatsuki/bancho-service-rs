use crate::common::context::Context;
use crate::common::error::{AppError, ServiceResult};
use crate::repositories::wrong_passwords::Attempt;
use crate::repositories::{ip_logs, wrong_passwords};
use std::net::IpAddr;
use tracing::warn;

const LIMIT_PER_ADDRESS: u64 = 20;
const LIMIT_PER_ACCOUNT: u64 = 10;
const LIMIT_PER_KNOWN_ADDRESS: u64 = 100;

/// Has to be called before checking a password, and [`attempt_succeeded`] after it if
/// the password is right. Over the limits, only addresses that the account was used from
/// before can go on. So nobody can lock players out by guessing wrong on purpose, and
/// after logging in to the website with a captcha, the game works from a new address too.
pub async fn begin_attempt<C: Context>(
    ctx: &C,
    ip_addr: IpAddr,
    user_id: Option<i64>,
    username_safe: &str,
    password_md5: &str,
) -> ServiceResult<Attempt> {
    let (attempt, wrong_passwords) =
        wrong_passwords::add(ctx, ip_addr, user_id, username_safe, password_md5).await?;

    let over_a_limit = wrong_passwords.from_address > LIMIT_PER_ADDRESS
        || wrong_passwords.for_account > LIMIT_PER_ACCOUNT;
    let may_go_on = !over_a_limit
        || (wrong_passwords.from_address <= LIMIT_PER_KNOWN_ADDRESS
            && is_known_address(ctx, user_id, ip_addr).await?);
    if may_go_on {
        return Ok(attempt);
    }

    wrong_passwords::remove(ctx, &attempt).await?;
    warn!(user_id, "Refused a password after too many wrong ones");
    Err(AppError::SessionsTooManyWrongPasswords)
}

pub async fn attempt_succeeded<C: Context>(ctx: &C, attempt: &Attempt) -> ServiceResult<()> {
    Ok(wrong_passwords::remove(ctx, attempt).await?)
}

async fn is_known_address<C: Context>(
    ctx: &C,
    user_id: Option<i64>,
    ip_addr: IpAddr,
) -> ServiceResult<bool> {
    let Some(user_id) = user_id else {
        return Ok(false);
    };
    let network = wrong_passwords::network(ip_addr);
    let known = ip_logs::fetch_ip_addresses(ctx, user_id).await?;
    Ok(known
        .iter()
        .filter_map(|known| known.parse().ok())
        .any(|known| wrong_passwords::network(known) == network))
}
