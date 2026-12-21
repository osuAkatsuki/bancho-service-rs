use crate::common::context::Context;
use crate::common::error::{ServiceResult, unexpected};
use crate::entities::bot;
use crate::entities::dan_attempts::{DanAttempt, DanAttemptFlaw, DanWatch, FinishedDanAttempt};
use crate::entities::gamemodes::Gamemode;
use crate::models::presences::PresenceAction;
use crate::models::sessions::Session;
use crate::repositories::streams::StreamName;
use crate::repositories::{dan_attempts, dans};
use crate::usecases::streams;
use bancho_protocol::messages::server::{SpectatorJoined, SpectatorLeft};
use bancho_protocol::structures::{Action, Mods, ReplayAction, ReplayFrameBundle};
use chrono::Utc;
use tracing::info;

/// Frames come sixty times a second, in bundles of about half a second. The first ones are missing, because the game
/// only sends them once it knows that the bot spectates, which is a moment after the song starts.
const LONGEST_GAP_MS: i32 = 5_000;

/// The intro can only be skipped, and only up to the first note, which every course has within twenty seconds.
const LONGEST_INTRO_MS: i32 = 20_000;

/// Numbers further ahead than this are from counting anew, and not from bundles that got lost.
const LONGEST_SEQUENCE_JUMP: u16 = 1_000;

/// A late request catches up again and a pause doesn't, so only what is left at the end counts. The game waits a few
/// seconds after the last note, some of them without frames.
const LONGEST_DELAY_MS: i64 = 8_000;

/// Lets the bot spectate a player while they play a dan course on their own.
///
/// Has to be called whenever the player's action changed.
pub async fn update_watch<C: Context>(
    ctx: &C,
    session: &Session,
    action: &PresenceAction,
) -> ServiceResult<()> {
    if is_playing_course(ctx, action).await? {
        start_watch(ctx, session, action).await
    } else {
        stop_watch(ctx, session).await
    }
}

async fn is_playing_course<C: Context>(ctx: &C, action: &PresenceAction) -> ServiceResult<bool> {
    if action.action != Action::Playing || action.mode != Gamemode::Mania {
        return Ok(false);
    }
    match dans::is_earnable_course(ctx, &action.beatmap_md5).await {
        Ok(is_earnable) => Ok(is_earnable),
        Err(e) => unexpected(e),
    }
}

async fn start_watch<C: Context>(
    ctx: &C,
    session: &Session,
    action: &PresenceAction,
) -> ServiceResult<()> {
    let watch = DanWatch {
        beatmap_md5: action.beatmap_md5.clone(),
        song_speed: song_speed(action.mods),
        attempt: DanAttempt::default(),
    };
    dan_attempts::set_watch(ctx, session.session_id, &watch).await?;
    info!(
        user_id = session.user_id,
        beatmap_md5 = watch.beatmap_md5,
        "Started watching a dan attempt"
    );

    let joined = SpectatorJoined {
        user_id: bot::BOT_ID as _,
    };
    let player = StreamName::User(session.session_id);
    streams::broadcast_message(ctx, player, joined, None, None).await
}

async fn stop_watch<C: Context>(ctx: &C, session: &Session) -> ServiceResult<()> {
    if !dan_attempts::remove_watch(ctx, session.session_id).await? {
        return Ok(());
    }
    let left = SpectatorLeft {
        user_id: bot::BOT_ID as _,
    };
    let player = StreamName::User(session.session_id);
    streams::broadcast_message(ctx, player, left, None, None).await
}

/// Follows an attempt, if the bot spectates this player.
pub async fn observe_frames<C: Context>(
    ctx: &C,
    session: &Session,
    bundle: &ReplayFrameBundle,
) -> ServiceResult<()> {
    let Some(mut watch) = dan_attempts::fetch_watch(ctx, session.session_id).await? else {
        return Ok(());
    };

    let now_ms = Utc::now().timestamp_millis();
    let finished = watch.attempt.observe(bundle, now_ms, watch.song_speed);
    dan_attempts::set_watch(ctx, session.session_id, &watch).await?;

    if let Some(finished) = finished {
        info!(
            user_id = session.user_id,
            beatmap_md5 = watch.beatmap_md5,
            total_score = finished.total_score,
            flaw = ?finished.flaw,
            "Watched a dan attempt to its end"
        );
        dan_attempts::set_finished(ctx, session.user_id, &watch.beatmap_md5, &finished).await?;
    }
    Ok(())
}

pub async fn fetch_finished<C: Context>(
    ctx: &C,
    user_id: i64,
    beatmap_md5: &str,
) -> ServiceResult<Option<FinishedDanAttempt>> {
    match dan_attempts::fetch_finished(ctx, user_id, beatmap_md5).await {
        Ok(finished) => Ok(finished),
        Err(e) => unexpected(e),
    }
}

fn song_speed(mods: Mods) -> f64 {
    if mods.has_any(Mods::Doubletime | Mods::Nightcore) {
        1.5
    } else if mods.has_any(Mods::Halftime) {
        0.75
    } else {
        1.0
    }
}

impl DanAttempt {
    /// Returns the attempt once it reached the end of the course. What comes after that belongs to the next one.
    fn observe(
        &mut self,
        bundle: &ReplayFrameBundle,
        now_ms: i64,
        song_speed: f64,
    ) -> Option<FinishedDanAttempt> {
        self.observe_sequence(bundle.sequence);
        for frame in &bundle.frames.0 {
            self.observe_song_time(frame.time);
            let delay_ms = delay_ms(now_ms, frame.time, song_speed);
            let smallest_ms = self.smallest_delay_ms.unwrap_or(delay_ms);
            self.smallest_delay_ms = Some(smallest_ms.min(delay_ms));
        }

        let finished = self.observe_action(bundle, now_ms, song_speed);
        self.last_sequence = Some(bundle.sequence);
        finished
    }

    fn observe_sequence(&mut self, sequence: u16) {
        if let Some(last_sequence) = self.last_sequence {
            let jump = sequence.wrapping_sub(last_sequence);
            if (2..=LONGEST_SEQUENCE_JUMP).contains(&jump) {
                self.add_flaw(DanAttemptFlaw::PartNotSeen);
            }
        }
    }

    fn observe_action(
        &mut self,
        bundle: &ReplayFrameBundle,
        now_ms: i64,
        song_speed: f64,
    ) -> Option<FinishedDanAttempt> {
        match bundle.action {
            ReplayAction::NewSong | ReplayAction::Fail | ReplayAction::SongSelect => {
                *self = Self::default();
                None
            }
            ReplayAction::Pause | ReplayAction::Unpause => {
                self.add_flaw(DanAttemptFlaw::Paused);
                None
            }
            ReplayAction::Skip => {
                if self
                    .seen_until_ms
                    .is_some_and(|time| time <= LONGEST_INTRO_MS)
                {
                    self.seen_until_ms = None;
                }
                None
            }
            ReplayAction::Completion => {
                std::mem::take(self).finish(bundle.score_frame.total_score, now_ms, song_speed)
            }
            ReplayAction::Standard | ReplayAction::WatchingOther => None,
        }
    }

    fn observe_song_time(&mut self, song_time_ms: i32) {
        if let Some(seen_until_ms) = self.seen_until_ms {
            let moved_ms = song_time_ms.saturating_sub(seen_until_ms);
            if moved_ms < -LONGEST_GAP_MS {
                // Songs only go back for a retry, and this one wasn't announced.
                *self = Self::default();
                return self.observe_song_time(song_time_ms);
            }
            if moved_ms > LONGEST_GAP_MS {
                self.add_flaw(DanAttemptFlaw::PartNotSeen);
            }
        } else if song_time_ms > LONGEST_INTRO_MS {
            self.add_flaw(DanAttemptFlaw::PartNotSeen);
        }
        self.seen_until_ms = Some(song_time_ms);
    }

    /// Returns None if there weren't any frames, because then it's not known what was finished.
    fn finish(
        mut self,
        total_score: i32,
        now_ms: i64,
        song_speed: f64,
    ) -> Option<FinishedDanAttempt> {
        let seen_until_ms = self.seen_until_ms?;
        let smallest_delay_ms = self.smallest_delay_ms?;
        if delay_ms(now_ms, seen_until_ms, song_speed) - smallest_delay_ms > LONGEST_DELAY_MS {
            self.add_flaw(DanAttemptFlaw::TookTooLong);
        }
        Some(FinishedDanAttempt {
            total_score,
            flaw: self.flaw,
        })
    }

    fn add_flaw(&mut self, flaw: DanAttemptFlaw) {
        self.flaw.get_or_insert(flaw);
    }
}

fn delay_ms(now_ms: i64, song_time_ms: i32, song_speed: f64) -> i64 {
    now_ms - (f64::from(song_time_ms) / song_speed) as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use bancho_protocol::structures::{ButtonState, ReplayFrame, ScoreFrame};

    const COURSE_MS: i32 = 480_000;
    const TOTAL_SCORE: i32 = 987_654;

    /// Sends what a game sends while the bot spectates it.
    struct SimulatedGame {
        attempt: DanAttempt,
        sequence: u16,
        clock_ms: i64,
        song_time_ms: i32,
        song_speed: f64,
    }

    impl SimulatedGame {
        /// The bot starts to spectate a moment after the song started.
        fn start() -> Self {
            Self::start_at(700, 1.0)
        }

        fn start_at(song_time_ms: i32, song_speed: f64) -> Self {
            Self {
                attempt: DanAttempt::default(),
                sequence: u16::MAX - 100,
                clock_ms: 1_800_000_000_000,
                song_time_ms,
                song_speed,
            }
        }

        fn send(
            &mut self,
            action: ReplayAction,
            song_times_ms: Vec<i32>,
        ) -> Option<FinishedDanAttempt> {
            let frames = song_times_ms
                .into_iter()
                .map(|time| ReplayFrame {
                    button_state: ButtonState::empty(),
                    taiko_byte: 0,
                    x: 0.0,
                    y: 0.0,
                    time,
                })
                .collect::<Vec<_>>();
            let bundle = ReplayFrameBundle {
                extra: 0,
                frames: frames.into(),
                action,
                score_frame: ScoreFrame {
                    total_score: TOTAL_SCORE,
                    ..Default::default()
                },
                sequence: self.sequence,
            };
            self.sequence = self.sequence.wrapping_add(1);
            self.attempt
                .observe(&bundle, self.clock_ms, self.song_speed)
        }

        /// The game sent a bundle that never arrived.
        fn lose_bundle(&mut self) {
            self.sequence = self.sequence.wrapping_add(1);
        }

        fn announce(&mut self, action: ReplayAction) {
            assert_eq!(self.send(action, vec![]), None);
        }

        /// Plays on, with a bundle every half second.
        fn play_until(&mut self, song_time_ms: i32) {
            while self.song_time_ms < song_time_ms {
                let bundle_start_ms = self.song_time_ms;
                self.advance(500);
                let song_times_ms = (bundle_start_ms..self.song_time_ms).step_by(17).collect();
                assert_eq!(self.send(ReplayAction::Standard, song_times_ms), None);
            }
        }

        /// The song goes on, but nothing arrives.
        fn advance(&mut self, real_ms: i32) {
            self.song_time_ms += (f64::from(real_ms) * self.song_speed) as i32;
            self.wait(real_ms);
        }

        /// The song stands still.
        fn wait(&mut self, real_ms: i32) {
            self.clock_ms += i64::from(real_ms);
        }

        fn complete(&mut self) -> Option<FinishedDanAttempt> {
            self.send(ReplayAction::Completion, vec![])
        }

        fn play_to_the_end(&mut self) -> Option<DanAttemptFlaw> {
            self.play_until(COURSE_MS);
            self.wait(3_000);
            let finished = self.complete().expect("the course was finished");
            assert_eq!(finished.total_score, TOTAL_SCORE);
            finished.flaw
        }
    }

    #[test]
    fn playing_through_is_clean_at_every_speed() {
        for song_speed in [0.75, 1.0, 1.5] {
            let mut game = SimulatedGame::start_at(700, song_speed);
            assert_eq!(game.play_to_the_end(), None, "{song_speed}");
        }
    }

    #[test]
    fn a_pause_counts_however_short_it_is() {
        let mut game = SimulatedGame::start();
        game.play_until(100_000);
        game.announce(ReplayAction::Pause);
        game.wait(200);
        game.announce(ReplayAction::Unpause);
        assert_eq!(game.play_to_the_end(), Some(DanAttemptFlaw::Paused));
    }

    #[test]
    fn a_song_that_stood_still_took_too_long() {
        let mut game = SimulatedGame::start();
        game.play_until(100_000);
        game.wait(20_000);
        assert_eq!(game.play_to_the_end(), Some(DanAttemptFlaw::TookTooLong));
    }

    #[test]
    fn a_slow_connection_that_catches_up_is_clean() {
        let mut game = SimulatedGame::start();
        game.play_until(100_000);
        let frames_ms = (game.song_time_ms..game.song_time_ms + 20_000).step_by(17);
        game.advance(20_000);
        assert_eq!(game.send(ReplayAction::Standard, frames_ms.collect()), None);
        assert_eq!(game.play_to_the_end(), None);
    }

    #[test]
    fn missing_frames_are_noticed() {
        let mut late = SimulatedGame::start_at(30_000, 1.0);
        assert_eq!(late.play_to_the_end(), Some(DanAttemptFlaw::PartNotSeen));

        let mut interrupted = SimulatedGame::start();
        interrupted.play_until(100_000);
        interrupted.advance(10_000);
        assert_eq!(
            interrupted.play_to_the_end(),
            Some(DanAttemptFlaw::PartNotSeen)
        );

        let mut ended_early = SimulatedGame::start();
        ended_early.play_until(100_000);
        ended_early.advance(COURSE_MS - 100_000);
        let finished = ended_early.complete().expect("the course was finished");
        assert_eq!(finished.flaw, Some(DanAttemptFlaw::TookTooLong));
    }

    #[test]
    fn a_pause_that_got_lost_is_not_clean() {
        let mut game = SimulatedGame::start();
        game.play_until(100_000);
        game.lose_bundle();
        game.wait(1_000);
        game.lose_bundle();
        assert_eq!(game.play_to_the_end(), Some(DanAttemptFlaw::PartNotSeen));
    }

    #[test]
    fn a_retry_starts_over() {
        for announcement in [
            Some(ReplayAction::NewSong),
            Some(ReplayAction::Fail),
            // A request with it can get lost.
            None,
        ] {
            let mut game = SimulatedGame::start();
            game.play_until(100_000);
            game.announce(ReplayAction::Pause);
            game.wait(60_000);
            if let Some(action) = announcement {
                game.announce(action);
            }
            game.song_time_ms = 0;
            assert_eq!(game.play_to_the_end(), None, "{announcement:?}");
        }
    }

    #[test]
    fn only_the_intro_can_be_skipped() {
        let mut intro = SimulatedGame::start();
        intro.play_until(16_000);
        intro.announce(ReplayAction::Skip);
        intro.song_time_ms = 19_000;
        assert_eq!(intro.play_to_the_end(), None);

        let mut too_far = SimulatedGame::start();
        too_far.play_until(1_000);
        too_far.announce(ReplayAction::Skip);
        too_far.song_time_ms = 200_000;
        assert_eq!(too_far.play_to_the_end(), Some(DanAttemptFlaw::PartNotSeen));

        let mut middle = SimulatedGame::start();
        middle.play_until(100_000);
        middle.announce(ReplayAction::Skip);
        middle.song_time_ms = 200_000;
        assert_eq!(middle.play_to_the_end(), Some(DanAttemptFlaw::PartNotSeen));
    }

    #[test]
    fn a_course_is_finished_once() {
        let mut game = SimulatedGame::start();
        assert_eq!(game.play_to_the_end(), None);
        assert_eq!(game.complete(), None);
    }
}
