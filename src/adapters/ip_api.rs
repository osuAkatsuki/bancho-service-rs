use crate::common::error::ServiceResult;
use serde::Deserialize;
use std::fmt::Display;
use std::net::IpAddr;
use std::sync::LazyLock;
use std::time::Duration;

/// Players wait for it when they log in.
const TIME_LIMIT: Duration = Duration::from_secs(5);

static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| reqwest::Client::new());

fn make_url<T: Display>(ip: T) -> String {
    format!("http://ip-api.com/json/{ip}?fields=countryCode,lat,lon")
}

#[derive(Debug, Deserialize)]
pub struct IPLocation {
    #[serde(rename = "countryCode")]
    pub country_code: Option<String>,
    #[serde(rename = "lat")]
    pub latitude: Option<f32>,
    #[serde(rename = "lon")]
    pub longitude: Option<f32>,
}

pub async fn get_ip_info(ip: IpAddr) -> ServiceResult<IPLocation> {
    let url = match ip.is_loopback() {
        true => make_url(""),
        false => make_url(ip),
    };
    let response = CLIENT.get(url).timeout(TIME_LIMIT).send().await?;
    Ok(response.json().await?)
}
