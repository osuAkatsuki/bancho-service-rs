use crate::common::location;
use bancho_protocol::structures::Country;

/// So that players in the same place aren't shown on top of each other
const MAX_OFFSET_KM: f32 = 1.0;

pub struct LocationInformation {
    pub country: Country,
    pub latitude: f32,
    pub longitude: f32,
}

impl LocationInformation {
    pub fn offset_randomly(mut self) -> Self {
        let (lat, lon) = location::displace_location(self.latitude, self.longitude, MAX_OFFSET_KM);
        self.latitude = lat;
        self.longitude = lon;
        self
    }
}
