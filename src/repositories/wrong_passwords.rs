use crate::common::context::{Context, PoolContext};
use std::net::{IpAddr, Ipv6Addr};

const WINDOW_SECS: i64 = 60 * 60;

// The website, the score server and the admin panel use the same counts, so that nobody can go on
// guessing in another place. The keys, the fingerprints and the limits have to match.

/// Counts as a wrong password until it's removed. Counting only after checking the
/// password would let many guesses through at the same moment.
pub struct Attempt {
    added_to: Vec<String>,
    fingerprint: String,
}

pub struct WrongPasswords {
    pub from_address: u64,
    pub for_account: u64,
}

/// An IPv6 network counts as one address, because one customer gets all of it.
pub fn network(ip_addr: IpAddr) -> String {
    match ip_addr.to_canonical() {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => {
            let [a, b, c, d, ..] = ip.segments();
            format!("{}/64", Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
        }
    }
}

fn make_address_key(ip_addr: IpAddr) -> String {
    format!("akatsuki:wrong_passwords:address:{}", network(ip_addr))
}

fn make_account_key(user_id: i64) -> String {
    format!("akatsuki:wrong_passwords:account:{user_id}")
}

/// Long enough that nobody can choose guesses that count as one.
fn make_fingerprint(account: &str, password_md5: &str) -> String {
    let digest = md5::compute(format!("{account}:{password_md5}"));
    format!("{digest:x}")[..16].to_owned()
}

/// Counts the password once for the address and once for the account, however often
/// it's tried: after a password change, a running game goes on sending the old one.
pub async fn add<C: Context>(
    ctx: &C,
    ip_addr: IpAddr,
    user_id: Option<i64>,
    username_safe: &str,
    password_md5: &str,
) -> anyhow::Result<(Attempt, WrongPasswords)> {
    let account = user_id.map_or_else(|| username_safe.to_owned(), |id| id.to_string());
    let fingerprint = make_fingerprint(&account, password_md5);
    let mut keys = vec![make_address_key(ip_addr)];
    keys.extend(user_id.map(make_account_key));

    let mut pipe = redis::pipe();
    pipe.atomic();
    for key in &keys {
        pipe.sadd(key, &fingerprint);
        pipe.cmd("EXPIRE")
            .arg(key)
            .arg(WINDOW_SECS)
            .arg("NX")
            .ignore();
        pipe.scard(key);
    }
    let mut redis = ctx.redis().await?;
    let replies: Vec<u64> = pipe.query_async(&mut *redis).await?;

    let (added, counts): (Vec<u64>, Vec<u64>) = replies
        .as_chunks()
        .0
        .iter()
        .map(|&[added, count]| (added, count))
        .unzip();
    let added_to = keys
        .into_iter()
        .zip(added)
        .filter_map(|(key, added)| (added == 1).then_some(key))
        .collect();
    Ok((
        Attempt {
            added_to,
            fingerprint,
        },
        WrongPasswords {
            from_address: counts.first().copied().unwrap_or_default(),
            for_account: counts.get(1).copied().unwrap_or_default(),
        },
    ))
}

pub async fn remove<C: Context>(ctx: &C, attempt: &Attempt) -> anyhow::Result<()> {
    if attempt.added_to.is_empty() {
        return Ok(());
    }
    let mut pipe = redis::pipe();
    for key in &attempt.added_to {
        pipe.srem(key, &attempt.fingerprint).ignore();
    }
    let mut redis = ctx.redis().await?;
    let _: () = pipe.query_async(&mut *redis).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // The website and the score server have the same test with the same values.
    #[test]
    fn matches_the_other_services() {
        for (ip_addr, network) in [
            ("1.2.3.4", "1.2.3.4"),
            ("::ffff:1.2.3.4", "1.2.3.4"),
            ("2001:db8:1:2:3:4:5:6", "2001:db8:1:2::/64"),
            ("2001:db8:0:0:ffff::abc", "2001:db8::/64"),
        ] {
            let key = make_address_key(ip_addr.parse().unwrap());
            assert_eq!(key, format!("akatsuki:wrong_passwords:address:{network}"));
        }
        assert_eq!(
            make_account_key(1001),
            "akatsuki:wrong_passwords:account:1001"
        );
        assert_eq!(
            make_fingerprint("1001", "5f4dcc3b5aa765d61d8327deb882cf99"),
            "ab5fdef78791e415"
        );
    }
}
