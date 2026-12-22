use serde::{Deserialize, Serialize};

/// A session that the bot spectates while it plays a dan course.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanWatch {
    pub beatmap_md5: String,
    /// How much faster than normal the song plays, because of mods.
    pub song_speed: f64,
    pub pausable_breaks: Vec<PausableBreak>,
    pub attempt: DanAttempt,
}

/// A part of a course in which it may be paused, in song time.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
pub struct PausableBreak {
    pub start_ms: i32,
    pub end_ms: i32,
}

/// What the bot has seen of one attempt. Retrying starts another one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanAttempt {
    /// The number of the last bundle of frames. They count up, so a jump means that some got lost.
    pub last_sequence: Option<u16>,
    /// Up to where the song was seen. None after skipping the intro, until it's known where the song went on.
    pub seen_until_ms: Option<i32>,
    /// How late the song was compared to the clock, when it was the least late. Only differences between delays of the
    /// same attempt mean something. None until there were frames.
    pub smallest_delay_ms: Option<i64>,
    /// When the game was paused, while it is in a break that allows it.
    pub paused_at_ms: Option<i64>,
    /// How long all of those pauses took. They don't make the song late.
    pub allowed_pauses_ms: i64,
    /// The first thing that keeps the attempt from being a clean one.
    pub flaw: Option<DanAttemptFlaw>,
    /// Whether the player knows about the flaw.
    #[serde(default)]
    pub told_player: bool,
}

impl Default for DanAttempt {
    fn default() -> Self {
        Self {
            last_sequence: None,
            seen_until_ms: Some(0),
            smallest_delay_ms: None,
            paused_at_ms: None,
            allowed_pauses_ms: 0,
            flaw: None,
            told_player: false,
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DanAttemptFlaw {
    /// The game said that it was paused where the course doesn't allow it.
    Paused,
    /// The first frames are from the middle of the course. Some can still come after a fail, when nothing is played.
    StartNotSeen,
    /// Frames of a later part of the course are missing.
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
    /// Whether the player knows about the flaw.
    #[serde(default)]
    pub told_player: bool,
}
