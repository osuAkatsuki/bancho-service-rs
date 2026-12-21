use serde::{Deserialize, Serialize};

/// A session that the bot spectates while it plays a dan course.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanWatch {
    pub beatmap_md5: String,
    /// How much faster than normal the song plays, because of mods.
    pub song_speed: f64,
    pub attempt: DanAttempt,
}

/// What the bot has seen of one attempt. Retrying starts another one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanAttempt {
    /// Up to where the song was seen. None if it may be anywhere next, which is after skipping the intro.
    pub seen_until_ms: Option<i32>,
    /// How late the song was compared to the clock, when it was the least late. Only differences between delays of the
    /// same attempt mean something. None until there were frames.
    pub smallest_delay_ms: Option<i64>,
    /// The first thing that keeps the attempt from being a clean one.
    pub flaw: Option<DanAttemptFlaw>,
}

impl Default for DanAttempt {
    fn default() -> Self {
        Self {
            seen_until_ms: Some(0),
            smallest_delay_ms: None,
            flaw: None,
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DanAttemptFlaw {
    /// The game said that it was paused.
    Paused,
    /// Frames of a part of the course are missing.
    PartNotSeen,
    /// It took longer than the course does.
    TookTooLong,
}

/// An attempt that reached the end of the course.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinishedDanAttempt {
    /// Tells which of a player's scores on the course this was.
    pub total_score: i32,
    pub flaw: Option<DanAttemptFlaw>,
}
