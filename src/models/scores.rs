use crate::entities::scores::LastUserScore as LastUserScoreEntity;
use bancho_protocol::structures::{Mode, Mods};

#[repr(i8)]
#[derive(Debug, PartialEq, Eq)]
pub enum ScoreStatus {
    Quit = 0,
    Failed = 1,
    Passed = 2,
    RankedScore = 3,
    /// A pass that can't become the best score, because of its mods
    Unranked = 4,
}

impl From<i8> for ScoreStatus {
    fn from(value: i8) -> Self {
        match value {
            1 => Self::Failed,
            2 => Self::Passed,
            3 => Self::RankedScore,
            4 => Self::Unranked,
            _ => Self::Quit,
        }
    }
}

pub struct LastUserScore {
    pub score_id: i64,
    pub user_id: i64,
    pub mode: Mode,
    pub mods: Mods,
    pub score: i64,
    pub performance: f32,
    pub max_combo: i32,
    pub accuracy: f32,
    pub time: i32,
    pub status: ScoreStatus,
    pub count_300: i16,
    pub count_100: i16,
    pub count_50: i16,
    pub miss_count: i16,

    pub beatmap_id: i32,
    pub beatmap_set_id: i32,
    pub beatmap_md5: String,
    pub song_name: String,
    pub beatmap_max_combo: i32,
}

impl From<LastUserScoreEntity> for LastUserScore {
    fn from(value: LastUserScoreEntity) -> Self {
        Self {
            score_id: value.score_id,
            user_id: value.user_id,
            mode: Mode::try_from(value.mode as u8).expect("invalid mode"),
            mods: Mods::from_bits_retain(value.mods as u32),
            score: value.score,
            performance: value.performance,
            max_combo: value.max_combo,
            accuracy: value.accuracy,
            time: value.time,
            status: ScoreStatus::from(value.status),
            count_300: value.count_300,
            count_100: value.count_100,
            count_50: value.count_50,
            miss_count: value.miss_count,
            beatmap_id: value.beatmap_id,
            beatmap_set_id: value.beatmap_set_id,
            beatmap_md5: value.beatmap_md5,
            song_name: value.song_name,
            beatmap_max_combo: value.beatmap_max_combo,
        }
    }
}

impl LastUserScore {
    /// "Quit", "Failed", or the grade of a pass.
    pub fn outcome(&self) -> &'static str {
        match self.status {
            ScoreStatus::Quit => "Quit",
            ScoreStatus::Failed => "Failed",
            ScoreStatus::Passed | ScoreStatus::RankedScore | ScoreStatus::Unranked => self.grade(),
        }
    }

    /// The grade that score-service counts for the play, with SS for its X.
    fn grade(&self) -> &'static str {
        match self.mode {
            Mode::Standard | Mode::Taiko => self.grade_by_hits(),
            Mode::Catch => grade_by_accuracy(self.accuracy, [98.0, 94.0, 90.0, 85.0]),
            Mode::Mania => grade_by_accuracy(self.accuracy, [95.0, 90.0, 80.0, 70.0]),
        }
    }

    fn grade_by_hits(&self) -> &'static str {
        let hits = [
            self.count_300,
            self.count_100,
            self.count_50,
            self.miss_count,
        ];
        let total = hits.into_iter().map(f32::from).sum::<f32>();
        if total == 0.0 {
            return "D";
        }

        let ratio_300 = f32::from(self.count_300) / total;
        let ratio_50 = f32::from(self.count_50) / total;
        let no_misses = self.miss_count == 0;
        if ratio_300 == 1.0 {
            "SS"
        } else if ratio_300 > 0.9 && ratio_50 <= 0.01 && no_misses {
            "S"
        } else if ratio_300 > 0.9 || (ratio_300 > 0.8 && no_misses) {
            "A"
        } else if ratio_300 > 0.8 || (ratio_300 > 0.7 && no_misses) {
            "B"
        } else if ratio_300 > 0.6 {
            "C"
        } else {
            "D"
        }
    }

    pub fn is_pass(&self) -> bool {
        !matches!(self.status, ScoreStatus::Quit | ScoreStatus::Failed)
    }

    pub fn is_full_combo(&self) -> bool {
        // The combo of a mania play depends on how long its notes are held
        self.miss_count == 0
            && (self.mode == Mode::Mania || self.max_combo >= self.beatmap_max_combo)
    }
}

fn grade_by_accuracy(accuracy: f32, above: [f32; 4]) -> &'static str {
    if accuracy >= 100.0 {
        return "SS";
    }
    ["S", "A", "B", "C"]
        .into_iter()
        .zip(above)
        .find_map(|(grade, limit)| (accuracy > limit).then_some(grade))
        .unwrap_or("D")
}
