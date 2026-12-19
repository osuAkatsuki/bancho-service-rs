use crate::common::context::{Context, PoolContext};
use redis::AsyncCommands;
use std::net::{IpAddr, Ipv6Addr};

const WINDOW_SECS: i64 = 60 * 60;

// hanayo and score-service-rs use the same counts, so that nobody can go on guessing
// in another place. The keys, the fingerprints and the limits have to match.

/// An IPv6 network counts as one address, because one customer gets all of it.
fn make_key(ip_addr: IpAddr) -> String {
    let network = match ip_addr.to_canonical() {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => {
            let [a, b, c, d, ..] = ip.segments();
            format!("{}/64", Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
        }
    };
    format!("akatsuki:wrong_passwords:{network}")
}

/// So short that many passwords share it, so it can't reveal one.
fn make_fingerprint(username_safe: &str, password_md5: &str) -> String {
    let digest = md5::compute(format!("{username_safe}:{password_md5}"));
    format!("{:02x}{:02x}", digest[0], digest[1])
}

/// Counts a wrong password once, however often it's tried: after a password change,
/// a running game goes on sending the old one.
pub async fn add<C: Context>(
    ctx: &C,
    ip_addr: IpAddr,
    username_safe: &str,
    password_md5: &str,
) -> anyhow::Result<()> {
    let key = make_key(ip_addr);
    let mut redis = ctx.redis().await?;
    let _: () = redis::pipe()
        .atomic()
        .sadd(&key, make_fingerprint(username_safe, password_md5))
        .expire(&key, WINDOW_SECS)
        .ignore()
        .query_async(&mut *redis)
        .await?;
    Ok(())
}

/// How many different wrong passwords were tried from the address within the window.
pub async fn count<C: Context>(ctx: &C, ip_addr: IpAddr) -> anyhow::Result<u64> {
    let mut redis = ctx.redis().await?;
    Ok(redis.scard(make_key(ip_addr)).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    // hanayo and score-service-rs have the same test with the same values.
    #[test]
    fn matches_the_other_services() {
        for (ip_addr, network) in [
            ("1.2.3.4", "1.2.3.4"),
            ("::ffff:1.2.3.4", "1.2.3.4"),
            ("2001:db8:1:2:3:4:5:6", "2001:db8:1:2::/64"),
            ("2001:db8:0:0:ffff::abc", "2001:db8::/64"),
        ] {
            let key = make_key(ip_addr.parse().unwrap());
            assert_eq!(key, format!("akatsuki:wrong_passwords:{network}"));
        }
        assert_eq!(
            make_fingerprint("some_player", "5f4dcc3b5aa765d61d8327deb882cf99"),
            "9efd"
        );
    }
}
