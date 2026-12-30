use crate::common::context::Context;
use crate::common::error::{AppError, ServiceResult};
use crate::repositories::{ip_logs, wrong_passwords};
use std::net::{IpAddr, Ipv6Addr};
use tracing::warn;

// The website, the score server and the admin panel use the same counts, so that nobody can go on
// guessing in another place. The keys, the fingerprints and the limits have to match.
const LIMIT_PER_ADDRESS: u64 = 20;
const LIMIT_PER_ACCOUNT: u64 = 10;
const LIMIT_PER_KNOWN_ADDRESS: u64 = 100;

/// Counts as a wrong password until [`Attempt::undo`] is called. Counting only after
/// checking the password would let many guesses through at the same moment.
pub struct Attempt {
    ip_addr: IpAddr,
    user_id: Option<i64>,
    fingerprint: String,
    added_to: Vec<String>,
}

impl Attempt {
    /// Adds the password to a key. Returns how many there are, and whether it wasn't there yet.
    async fn count<C: Context>(&mut self, ctx: &C, key: String) -> ServiceResult<(u64, bool)> {
        let (is_new, count) = wrong_passwords::add(ctx, &key, &self.fingerprint).await?;
        if is_new {
            self.added_to.push(key);
        }
        Ok((count, is_new))
    }

    /// Has to be called if the password was wrong. The same one is only logged once an hour.
    pub fn log_failure(&self) {
        if !self.added_to.is_empty() {
            self.log(false);
        }
    }

    /// Never includes what was entered, because people sometimes type their password into
    /// the wrong field. Lines with this event are kept for a shorter time than others,
    /// because of the address (see config/loki in hetzner-infra).
    fn log(&self, refused: bool) {
        warn!(
            event = "failed_login",
            ip = %self.ip_addr,
            user_id = self.user_id,
            refused,
            "Failed login"
        );
    }

    /// Has to be called if the password was right.
    pub async fn undo<C: Context>(&self, ctx: &C) -> ServiceResult<()> {
        for key in &self.added_to {
            wrong_passwords::remove(ctx, key, &self.fingerprint).await?;
        }
        Ok(())
    }
}

/// Has to be called before checking a password. It counts the password once for the
/// address and once for the account, however often it's tried: after a password change, a
/// running game goes on sending the old one.
///
/// Over the limits, only addresses that the account was used from before can go on. So
/// nobody can lock players out by guessing wrong on purpose, and after logging in to the
/// website with a captcha, the game works from a new address too.
pub async fn begin_attempt<C: Context>(
    ctx: &C,
    ip_addr: IpAddr,
    user_id: Option<i64>,
    username_safe: &str,
    password_md5: &str,
) -> ServiceResult<Attempt> {
    let account = account_name(user_id, username_safe);
    let mut attempt = Attempt {
        ip_addr,
        user_id,
        fingerprint: make_fingerprint(&account, password_md5),
        added_to: vec![],
    };

    // The account comes second, so that a refused address never touches its count.
    let address_key = format!("akatsuki:wrong_passwords:address:{}", network(ip_addr));
    let (from_address, is_new) = attempt.count(ctx, address_key).await?;
    let mut may_go_on = !is_full(from_address, LIMIT_PER_ADDRESS, is_new)
        || (from_address <= LIMIT_PER_KNOWN_ADDRESS
            && is_known_address(ctx, user_id, ip_addr).await?);
    if may_go_on {
        let account_key = format!("akatsuki:wrong_passwords:account:{account}");
        let (for_account, is_new) = attempt.count(ctx, account_key).await?;
        may_go_on = !is_full(for_account, LIMIT_PER_ACCOUNT, is_new)
            || is_known_address(ctx, user_id, ip_addr).await?;
    }
    if may_go_on {
        return Ok(attempt);
    }

    attempt.log(true);
    attempt.undo(ctx).await?;
    Err(AppError::SessionsTooManyWrongPasswords)
}

async fn is_known_address<C: Context>(
    ctx: &C,
    user_id: Option<i64>,
    ip_addr: IpAddr,
) -> ServiceResult<bool> {
    let Some(user_id) = user_id else {
        return Ok(false);
    };
    let known = ip_logs::fetch_ip_addresses(ctx, user_id).await?;
    Ok(known
        .iter()
        .filter_map(|known| known.parse().ok())
        .any(|known| network(known) == network(ip_addr)))
}

/// Whether an attempt goes over a limit. Once the limit is reached, every password that isn't counted yet goes over it,
/// and so does every one that is: otherwise the answer would tell which passwords somebody tried.
fn is_full(count: u64, limit: u64, is_new: bool) -> bool {
    count > limit || (count == limit && !is_new)
}

/// Names without an account are counted too, so that it can't be seen which ones exist.
fn account_name(user_id: Option<i64>, username_safe: &str) -> String {
    user_id.map_or_else(
        || format!("unknown:{}", short_md5(username_safe)),
        |user_id| user_id.to_string(),
    )
}

fn make_fingerprint(account: &str, password_md5: &str) -> String {
    short_md5(&format!("{account}:{password_md5}"))
}

/// Long enough that nobody can choose guesses that count as one.
fn short_md5(value: &str) -> String {
    format!("{:x}", md5::compute(value))[..16].to_owned()
}

/// An IPv6 network counts as one address, because one customer gets all of it.
fn network(ip_addr: IpAddr) -> String {
    match ip_addr.to_canonical() {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => {
            let [a, b, c, d, ..] = ip.segments();
            format!("{}/64", Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The website and the score server have the same test with the same values.
    #[test]
    fn matches_the_other_services() {
        for (ip_addr, expected) in [
            ("1.2.3.4", "1.2.3.4"),
            ("::ffff:1.2.3.4", "1.2.3.4"),
            ("2001:db8:1:2:3:4:5:6", "2001:db8:1:2::/64"),
            ("2001:db8:0:0:ffff::abc", "2001:db8::/64"),
        ] {
            assert_eq!(network(ip_addr.parse().unwrap()), expected);
        }
        assert_eq!(account_name(Some(1001), "some_player"), "1001");
        assert_eq!(account_name(None, "nobody"), "unknown:6e854442cd2a940c");
        assert_eq!(
            make_fingerprint("1001", "5f4dcc3b5aa765d61d8327deb882cf99"),
            "ab5fdef78791e415"
        );
    }

    // The website, the score server, the admin panel and performance-service have the same test with the same values.
    #[test]
    fn a_full_set_refuses_every_password_it_doesnt_add() {
        for (count, limit, is_new, full) in [
            (9, 10, true, false),
            (9, 10, false, false),
            (10, 10, true, false),
            (10, 10, false, true),
            (11, 10, true, true),
        ] {
            assert_eq!(
                is_full(count, limit, is_new),
                full,
                "{count} {limit} {is_new}"
            );
        }
    }
}
