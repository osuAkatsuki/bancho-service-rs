use crate::common::context::Context;
use crate::common::error::{ServiceResult, unexpected};
use crate::entities::bot;
use crate::entities::dan_attempts::{
    DanAttempt, DanAttemptFlaw, DanWatch, FinishedDanAttempt, PausableBreak,
};
use crate::entities::gamemodes::Gamemode;
use crate::models::presences::PresenceAction;
use crate::models::sessions::Session;
use crate::repositories::streams::StreamName;
use crate::repositories::{dan_attempts, dans};
use crate::usecases::streams;
use bancho_protocol::messages::server::{ChatMessage, SpectatorJoined, SpectatorLeft};
use bancho_protocol::structures::{Action, IrcMessage, Mods, ReplayAction, ReplayFrameBundle};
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

/// Score-service gives no dan for a score with one of them. If it allows one that isn't allowed here, it refuses good
/// scores with it, because nobody watched them.
const DISALLOWED_MODS: Mods = Mods::from_bits_retain(
    Mods::NoFail.bits() | Mods::Easy.bits() | Mods::Halftime.bits() | Mods::Random.bits(),
);

/// Lets the bot spectate a player while they play a course on their own that can earn them a dan.
///
/// Has to be called whenever the player's action changed.
pub async fn update_watch<C: Context>(
    ctx: &C,
    session: &Session,
    action: &PresenceAction,
) -> ServiceResult<()> {
    if can_earn_dan(ctx, session, action).await? {
        start_watch(ctx, session, action).await
    } else {
        stop_watch(ctx, session).await
    }
}

async fn can_earn_dan<C: Context>(
    ctx: &C,
    session: &Session,
    action: &PresenceAction,
) -> ServiceResult<bool> {
    if action.action != Action::Playing
        || action.mode != Gamemode::Mania
        || action.mods.has_any(DISALLOWED_MODS)
    {
        return Ok(false);
    }
    let has_score_v2 = action.mods.contains(Mods::ScoreV2);
    match dans::can_earn_with_course(ctx, session.user_id, &action.beatmap_md5, has_score_v2).await
    {
        Ok(can_earn) => Ok(can_earn),
        Err(e) => unexpected(e),
    }
}

async fn start_watch<C: Context>(
    ctx: &C,
    session: &Session,
    action: &PresenceAction,
) -> ServiceResult<()> {
    let pausable_breaks = match dans::fetch_pausable_breaks(ctx, &action.beatmap_md5).await {
        Ok(pausable_breaks) => pausable_breaks,
        Err(e) => return unexpected(e),
    };
    let watch = DanWatch {
        beatmap_md5: action.beatmap_md5.clone(),
        song_speed: song_speed(action.mods),
        pausable_breaks,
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
    let last_sequence = watch.attempt.last_sequence;
    let finished = watch
        .attempt
        .observe(bundle, now_ms, watch.song_speed, &watch.pausable_breaks);
    if let Some(message) = watch.attempt.message_to_player(bundle, last_sequence) {
        tell_player(ctx, session, message).await?;
        watch.attempt.told_player = true;
        info!(
            user_id = session.user_id,
            beatmap_md5 = watch.beatmap_md5,
            flaw = ?watch.attempt.flaw,
            "Told a player that their dan attempt can't count anymore"
        );
    }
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

async fn tell_player<C: Context>(ctx: &C, session: &Session, message: &str) -> ServiceResult<()> {
    let message = IrcMessage {
        sender: bot::BOT_NAME,
        sender_id: bot::BOT_ID as _,
        text: message,
        recipient: &session.username,
    };
    let player = StreamName::User(session.session_id);
    streams::broadcast_message(ctx, player, ChatMessage(&message), None, None).await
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
        pausable_breaks: &[PausableBreak],
    ) -> Option<FinishedDanAttempt> {
        self.observe_sequence(bundle.sequence);
        // The game sends nothing while it is paused, so whatever comes next is the end of the pause.
        if let Some(paused_at_ms) = self.paused_at_ms.take() {
            self.allowed_pauses_ms += now_ms - paused_at_ms;
        }
        for frame in &bundle.frames.0 {
            self.observe_song_time(frame.time);
            let delay_ms = self.delay_ms(now_ms, frame.time, song_speed);
            let smallest_ms = self.smallest_delay_ms.unwrap_or(delay_ms);
            self.smallest_delay_ms = Some(smallest_ms.min(delay_ms));
        }

        let finished = self.observe_action(bundle, now_ms, song_speed, pausable_breaks);
        self.last_sequence = Some(bundle.sequence);
        finished
    }

    fn observe_sequence(&mut self, sequence: u16) {
        if let Some(last_sequence) = self.last_sequence {
            let jump = sequence.wrapping_sub(last_sequence);
            if (2..=LONGEST_SEQUENCE_JUMP).contains(&jump) {
                self.miss_part();
            }
        }
    }

    fn observe_action(
        &mut self,
        bundle: &ReplayFrameBundle,
        now_ms: i64,
        song_speed: f64,
        pausable_breaks: &[PausableBreak],
    ) -> Option<FinishedDanAttempt> {
        match bundle.action {
            ReplayAction::NewSong | ReplayAction::Fail | ReplayAction::SongSelect => {
                *self = Self::default();
                None
            }
            ReplayAction::Pause | ReplayAction::Unpause if !self.is_in(pausable_breaks) => {
                self.add_flaw(DanAttemptFlaw::Paused);
                None
            }
            ReplayAction::Pause => {
                self.paused_at_ms = Some(now_ms - self.lateness_ms(now_ms, song_speed));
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
            ReplayAction::Standard | ReplayAction::Unpause | ReplayAction::WatchingOther => None,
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
                self.miss_part();
            }
        } else if song_time_ms > LONGEST_INTRO_MS {
            self.miss_part();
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
        let delay_ms = self.delay_ms(now_ms, seen_until_ms, song_speed);
        if delay_ms - smallest_delay_ms > LONGEST_DELAY_MS {
            self.add_flaw(DanAttemptFlaw::TookTooLong);
        }
        Some(FinishedDanAttempt {
            total_score,
            flaw: self.flaw,
            told_player: self.told_player,
        })
    }

    fn is_in(&self, breaks: &[PausableBreak]) -> bool {
        self.seen_until_ms.is_some_and(|song_time_ms| {
            breaks
                .iter()
                .any(|b| (b.start_ms..=b.end_ms).contains(&song_time_ms))
        })
    }

    /// How long ago the last frame was played, going by the frames that arrived the fastest. Longer than a slow
    /// connection explains, the song stood still, and that part isn't lateness.
    fn lateness_ms(&self, now_ms: i64, song_speed: f64) -> i64 {
        let (Some(seen_until_ms), Some(smallest_delay_ms)) =
            (self.seen_until_ms, self.smallest_delay_ms)
        else {
            return 0;
        };
        let delay_ms = self.delay_ms(now_ms, seen_until_ms, song_speed);
        (delay_ms - smallest_delay_ms).min(LONGEST_DELAY_MS)
    }

    fn delay_ms(&self, now_ms: i64, song_time_ms: i32, song_speed: f64) -> i64 {
        let song_took_ms = (f64::from(song_time_ms) / song_speed) as i64;
        now_ms - self.allowed_pauses_ms - song_took_ms
    }

    fn miss_part(&mut self) {
        let saw_frames = self.smallest_delay_ms.is_some();
        self.add_flaw(if saw_frames {
            DanAttemptFlaw::PartNotSeen
        } else {
            DanAttemptFlaw::StartNotSeen
        });
    }

    /// Players hear of a flaw once they play on with it, so that they can retry. The game also says that it is paused
    /// when they fail, and whoever paused to retry doesn't need to know. Score-service tells them about the other
    /// flaws, if their score would have earned the dan.
    fn message_to_player(
        &self,
        bundle: &ReplayFrameBundle,
        last_sequence: Option<u16>,
    ) -> Option<&'static str> {
        let plays_on = matches!(
            bundle.action,
            ReplayAction::Standard | ReplayAction::Unpause
        );
        // A late bundle can be from before a fail or a retry.
        let is_newest = last_sequence.is_none_or(|last_sequence| {
            (1..=LONGEST_SEQUENCE_JUMP).contains(&bundle.sequence.wrapping_sub(last_sequence))
        });
        if self.told_player || !plays_on || !is_newest {
            return None;
        }
        match self.flaw? {
            DanAttemptFlaw::Paused => Some(
                "This run can't earn the dan anymore, because the game was paused where the course doesn't allow it. \
                Switching to another window pauses the game too. If you retry, the new run can count.",
            ),
            DanAttemptFlaw::PartNotSeen => Some(
                "This run can't earn the dan anymore, because I lost sight of it for a moment and couldn't check for \
                pauses. That can happen with an unstable connection. If you retry, the new run can count.",
            ),
            DanAttemptFlaw::StartNotSeen | DanAttemptFlaw::TookTooLong => None,
        }
    }

    fn add_flaw(&mut self, flaw: DanAttemptFlaw) {
        self.flaw.get_or_insert(flaw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bancho_protocol::structures::{ButtonState, ReplayFrame, ScoreFrame};

    const COURSE_MS: i32 = 480_000;
    const TOTAL_SCORE: i32 = 987_654;
    const PAUSABLE_BREAKS: [PausableBreak; 2] = [
        PausableBreak {
            start_ms: 120_000,
            end_ms: 130_000,
        },
        PausableBreak {
            start_ms: 240_000,
            end_ms: 250_000,
        },
    ];

    /// Sends what a game sends while the bot spectates it.
    struct SimulatedGame {
        attempt: DanAttempt,
        messages: Vec<&'static str>,
        sequence: u16,
        clock_ms: i64,
        song_time_ms: i32,
        song_speed: f64,
        pausable_breaks: &'static [PausableBreak],
    }

    impl SimulatedGame {
        /// The bot starts to spectate a moment after the song started.
        fn start() -> Self {
            Self::start_at(700, 1.0)
        }

        fn start_at(song_time_ms: i32, song_speed: f64) -> Self {
            Self {
                attempt: DanAttempt::default(),
                messages: vec![],
                sequence: u16::MAX - 100,
                clock_ms: 1_800_000_000_000,
                song_time_ms,
                song_speed,
                pausable_breaks: &[],
            }
        }

        fn start_with_pausable_breaks() -> Self {
            Self {
                pausable_breaks: &PAUSABLE_BREAKS,
                ..Self::start()
            }
        }

        fn send(
            &mut self,
            action: ReplayAction,
            song_times_ms: Vec<i32>,
        ) -> Option<FinishedDanAttempt> {
            let sequence = self.sequence;
            self.sequence = self.sequence.wrapping_add(1);
            self.arrive(sequence, action, song_times_ms)
        }

        fn arrive(
            &mut self,
            sequence: u16,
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
                sequence,
            };
            let last_sequence = self.attempt.last_sequence;
            let finished = self.attempt.observe(
                &bundle,
                self.clock_ms,
                self.song_speed,
                self.pausable_breaks,
            );
            if let Some(message) = self.attempt.message_to_player(&bundle, last_sequence) {
                self.messages.push(message);
                self.attempt.told_player = true;
            }
            finished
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

        fn pause_for(&mut self, real_ms: i32) {
            self.announce(ReplayAction::Pause);
            self.wait(real_ms);
            self.announce(ReplayAction::Unpause);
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
        game.play_until(125_000);
        game.pause_for(200);
        assert_eq!(game.play_to_the_end(), Some(DanAttemptFlaw::Paused));
    }

    #[test]
    fn whoever_plays_on_after_a_pause_is_told_once() {
        let mut game = SimulatedGame::start();
        game.play_until(100_000);
        game.announce(ReplayAction::Pause);
        assert_eq!(game.messages.len(), 0);
        game.announce(ReplayAction::Unpause);
        assert_eq!(game.messages.len(), 1);
        assert!(game.messages[0].contains("was paused"));

        game.play_until(200_000);
        game.pause_for(200);
        game.play_until(COURSE_MS);
        let finished = game.complete().expect("the course was finished");
        assert!(finished.told_player);
        assert_eq!(game.messages.len(), 1);
    }

    #[test]
    fn whoever_retries_after_a_message_is_told_again_only_if_they_pause_again() {
        let mut game = SimulatedGame::start();
        for expected_messages in [1, 2] {
            game.play_until(100_000);
            game.pause_for(200);
            assert_eq!(game.messages.len(), expected_messages);
            game.announce(ReplayAction::NewSong);
            game.song_time_ms = 0;
        }
        game.play_until(COURSE_MS);
        let finished = game.complete().expect("the course was finished");
        assert_eq!((finished.flaw, finished.told_player), (None, false));
        assert_eq!(game.messages.len(), 2);
    }

    #[test]
    fn failing_and_pausing_to_retry_need_no_message() {
        for announcements in [
            [ReplayAction::Pause, ReplayAction::Fail],
            [ReplayAction::Fail, ReplayAction::Pause],
            [ReplayAction::Pause, ReplayAction::SongSelect],
        ] {
            let mut game = SimulatedGame::start();
            game.play_until(100_000);
            for announcement in announcements {
                game.announce(announcement);
            }
            game.announce(ReplayAction::NewSong);
            game.song_time_ms = 0;
            assert_eq!(game.play_to_the_end(), None, "{announcements:?}");
            assert_eq!(game.messages, [""; 0], "{announcements:?}");
        }
    }

    #[test]
    fn late_frames_from_before_a_fail_or_a_retry_need_no_message() {
        for overtaken_by in [
            vec![ReplayAction::Pause],
            vec![ReplayAction::Fail, ReplayAction::Pause],
            vec![ReplayAction::NewSong],
        ] {
            let mut game = SimulatedGame::start();
            game.play_until(100_000);
            let late_sequence = game.sequence;
            game.lose_bundle();
            for action in &overtaken_by {
                game.announce(*action);
            }
            game.song_time_ms = 0;
            if overtaken_by == [ReplayAction::NewSong] {
                game.play_until(500);
            }
            let late_frames = (100_000..100_500).step_by(17).collect();
            game.arrive(late_sequence, ReplayAction::Standard, late_frames);
            if overtaken_by != [ReplayAction::NewSong] {
                game.announce(ReplayAction::NewSong);
            }
            assert_eq!(game.play_to_the_end(), None, "{overtaken_by:?}");
            assert_eq!(game.messages, [""; 0], "{overtaken_by:?}");
        }
    }

    #[test]
    fn frames_that_come_after_the_end_need_no_message() {
        for end in [ReplayAction::Completion, ReplayAction::Fail] {
            let mut game = SimulatedGame::start();
            game.play_until(100_000);
            game.send(end, vec![]);
            game.play_until(103_000);
            assert_eq!(game.messages, [""; 0], "{end:?}");
        }
    }

    #[test]
    fn whoever_the_bot_lost_sight_of_is_told() {
        let mut game = SimulatedGame::start();
        game.play_until(100_000);
        game.lose_bundle();
        game.play_until(101_000);
        assert_eq!(game.messages.len(), 1);
        assert!(game.messages[0].contains("lost sight"));
    }

    #[test]
    fn pausing_in_pausable_breaks_is_clean_however_long_it_is() {
        let mut game = SimulatedGame::start_with_pausable_breaks();
        game.play_until(125_000);
        game.pause_for(200);
        game.pause_for(20 * 60_000);
        game.play_until(245_000);
        game.pause_for(60_000);
        assert_eq!(game.play_to_the_end(), None);
    }

    #[test]
    fn allowed_pauses_that_are_reported_late_are_clean() {
        let mut game = SimulatedGame::start_with_pausable_breaks();
        for song_time_ms in [125_000, 245_000] {
            game.play_until(song_time_ms);
            game.wait(6_000);
            game.pause_for(1_000);
        }
        assert_eq!(game.play_to_the_end(), None);
    }

    #[test]
    fn pausing_outside_of_the_pausable_breaks_counts() {
        for song_time_ms in [100_000, 119_000, 131_000, 300_000] {
            let mut game = SimulatedGame::start_with_pausable_breaks();
            game.play_until(song_time_ms);
            game.pause_for(200);
            assert_eq!(
                game.play_to_the_end(),
                Some(DanAttemptFlaw::Paused),
                "{song_time_ms}"
            );
        }
    }

    #[test]
    fn an_allowed_pause_doesnt_excuse_a_song_that_stood_still() {
        for stood_still_at_ms in [100_000, 200_000] {
            let mut game = SimulatedGame::start_with_pausable_breaks();
            for song_time_ms in [100_000, 125_000, 200_000] {
                game.play_until(song_time_ms);
                if song_time_ms == 125_000 {
                    game.pause_for(60_000);
                }
                if song_time_ms == stood_still_at_ms {
                    game.wait(20_000);
                }
            }
            assert_eq!(game.play_to_the_end(), Some(DanAttemptFlaw::TookTooLong));
        }
    }

    #[test]
    fn an_allowed_pause_is_over_when_the_song_goes_on() {
        let mut game = SimulatedGame::start_with_pausable_breaks();
        game.play_until(125_000);
        game.announce(ReplayAction::Pause);
        game.play_until(200_000);
        game.wait(20_000);
        game.play_until(245_000);
        game.announce(ReplayAction::Unpause);
        assert_eq!(game.play_to_the_end(), Some(DanAttemptFlaw::TookTooLong));
    }

    #[test]
    fn a_retry_after_an_allowed_pause_is_clean() {
        let mut game = SimulatedGame::start_with_pausable_breaks();
        game.play_until(125_000);
        game.pause_for(60_000);
        game.song_time_ms = 0;
        assert_eq!(game.play_to_the_end(), None);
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
        assert_eq!(late.play_to_the_end(), Some(DanAttemptFlaw::StartNotSeen));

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
