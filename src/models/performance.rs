use crate::entities::tillerino::NowPlayingState;
use bancho_protocol::structures::Mods;
use std::str::FromStr;

/// A play to calculate the pp of. Without an accuracy, it's calculated for several.
pub struct PerformanceRequestArgs {
    pub beatmap_id: i32,
    pub beatmap_md5: String,
    pub beatmap_song_name: String,
    pub beatmap_max_combo: i32,

    pub mode: i32,
    pub mods: u32,
    pub accuracy: Option<f32>,
    pub max_combo: Option<i32>,
    pub miss_count: i32,
}

impl From<NowPlayingState> for PerformanceRequestArgs {
    fn from(value: NowPlayingState) -> Self {
        Self {
            beatmap_id: value.beatmap_id,
            beatmap_md5: value.beatmap_md5,
            beatmap_song_name: value.beatmap_song_name,
            beatmap_max_combo: value.beatmap_max_combo,
            mode: value.mode as _,
            mods: with_double_time(Mods::from_bits_retain(value.mods)).bits(),
            accuracy: None,
            max_combo: None,
            miss_count: 0,
        }
    }
}

impl PerformanceRequestArgs {
    pub fn with(self, changes: PlayChanges) -> Self {
        Self {
            mods: changes.mods.map_or(self.mods, |mods| mods.bits()),
            accuracy: changes.accuracy,
            max_combo: changes.max_combo,
            miss_count: changes.miss_count.unwrap_or(0),
            ..self
        }
    }
}

/// What a player types after `!with`, such as `HDDT 97% 500x 2m`.
#[derive(Debug, Default, PartialEq)]
pub struct PlayChanges {
    pub mods: Option<Mods>,
    pub accuracy: Option<f32>,
    pub max_combo: Option<i32>,
    pub miss_count: Option<i32>,
}

/// The part of the text that means nothing to us.
#[derive(Debug, PartialEq)]
pub struct NotUnderstood(pub String);

const UNITS: [&str; 5] = ["%", "x", "m", "miss", "misses"];

/// A lower number without a unit is more likely a combo or misses than an accuracy.
const MIN_ACCURACY_WITHOUT_UNIT: f32 = 50.0;

impl FromStr for PlayChanges {
    type Err = NotUnderstood;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut changes = Self::default();
        let text = text.to_lowercase();
        let mut words = text.split_whitespace().peekable();
        while let Some(word) = words.next() {
            let is_number = f32::from_str(word).is_ok();
            let unit = words.next_if(|next| is_number && UNITS.contains(next));
            let word = format!("{word}{}", unit.unwrap_or_default());
            if !changes.add(word.trim_start_matches(['+', '-'])) {
                return Err(NotUnderstood(word));
            }
        }
        Ok(changes)
    }
}

impl PlayChanges {
    /// Returns whether the word was understood. Only mods can be spread over several words.
    fn add(&mut self, word: &str) -> bool {
        if let Some(accuracy) = parse_accuracy(word) {
            self.accuracy.replace(accuracy).is_none()
        } else if let Some(max_combo) = parse_count(word, &["x"]) {
            self.max_combo.replace(max_combo).is_none()
        } else if let Some(miss_count) = parse_count(word, &["misses", "miss", "m"]) {
            self.miss_count.replace(miss_count).is_none()
        } else if let Some(mods) = parse_mods(word) {
            self.mods = Some(self.mods.unwrap_or(Mods::None) | mods);
            true
        } else {
            false
        }
    }
}

fn parse_accuracy(word: &str) -> Option<f32> {
    let (number, min) = match word.strip_suffix('%') {
        Some(number) => (number, 0.0),
        None => (word, MIN_ACCURACY_WITHOUT_UNIT),
    };
    let accuracy = f32::from_str(&number.replace(',', ".")).ok()?;
    (min..=100.0).contains(&accuracy).then_some(accuracy)
}

fn parse_count(word: &str, units: &[&str]) -> Option<i32> {
    let number = units.iter().find_map(|unit| word.strip_suffix(unit))?;
    number.parse::<u16>().ok().map(i32::from)
}

fn parse_mods(word: &str) -> Option<Mods> {
    if ["nm", "nomod"].contains(&word) {
        return Some(Mods::None);
    }

    let codes = word.to_uppercase();
    let mods = codes
        .as_bytes()
        .chunks(2)
        .map(Mods::from_code)
        .try_fold(Mods::None, |mods, code| {
            (code != Mods::None).then_some(mods | code)
        })?;
    (mods != Mods::None).then(|| with_double_time(mods))
}

/// The pp calculation takes the speed from DoubleTime only, and the game names just Nightcore in a /np.
fn with_double_time(mods: Mods) -> Mods {
    match mods.contains(Mods::Nightcore) {
        true => mods | Mods::Doubletime,
        false => mods,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> PlayChanges {
        text.parse().unwrap()
    }

    #[test]
    fn reads_mods_however_they_are_written() {
        let expected = PlayChanges {
            mods: Some(Mods::Hidden | Mods::Doubletime | Mods::Relax),
            ..Default::default()
        };
        for text in [
            "HDDTRX", "hddtrx", "+HdDtRx", "-rxdthd", "hd dt rx", " dthdrx ",
        ] {
            assert_eq!(parse(text), expected, "{text}");
        }
        assert_eq!(parse("rx").mods, Some(Mods::Relax));
        assert_eq!(parse("nm").mods, Some(Mods::None));
        assert_eq!(parse("nc").mods, Some(Mods::Nightcore | Mods::Doubletime));
        assert_eq!(parse("").mods, None);
    }

    #[test]
    fn reads_accuracy_combo_and_misses() {
        let expected = PlayChanges {
            mods: Some(Mods::Doubletime),
            accuracy: Some(97.5),
            max_combo: Some(500),
            miss_count: Some(19),
        };
        for text in [
            "DT 97.5% 500x 19m",
            "dt 97.5 500 x 19 miss",
            "19misses 500X 97,5% dt",
        ] {
            assert_eq!(parse(text), expected, "{text}");
        }
    }

    #[test]
    fn names_what_it_does_not_understand() {
        for (text, word) in [
            ("dt taiko", "taiko"),
            ("hdd", "hdd"),
            ("relac", "relac"),
            ("hddt 95% 1", "1"),
            ("95% 96%", "96%"),
            ("101%", "101%"),
            ("nan", "nan"),
            ("x", "x"),
            ("é", "é"),
        ] {
            let result = PlayChanges::from_str(text);
            assert_eq!(result, Err(NotUnderstood(word.to_owned())), "{text}");
        }
    }
}
