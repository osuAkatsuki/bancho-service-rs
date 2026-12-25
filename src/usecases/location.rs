use crate::adapters::ip_api;
use crate::common::country_positions::country_position;
use crate::models::location::LocationInformation;
use bancho_protocol::structures::Country;
use std::net::IpAddr;
use tracing::warn;

pub async fn get_location(
    ip_address: IpAddr,
    user_country: Country,
    share_city: bool,
) -> LocationInformation {
    match ip_api::get_ip_info(ip_address).await {
        Ok(location) => {
            let country = location.country_code.map_or(user_country, |code| {
                Country::try_from_iso3166_2(&code).unwrap_or(user_country)
            });
            let (latitude, longitude) = match share_city {
                true => location.latitude.zip(location.longitude),
                false => country_position(country.code()),
            }
            .unwrap_or((0.0, 0.0));
            LocationInformation {
                country,
                latitude,
                longitude,
            }
            .offset_randomly()
        }
        Err(e) => {
            warn!(
                ip_address = ip_address.to_string(),
                "Failed getting location for IP address: {e:?}"
            );
            LocationInformation {
                country: user_country,
                latitude: 0.0,
                longitude: 0.0,
            }
        }
    }
}
