use crate::adapters::beatmaps_service;
use crate::commands::{COMMAND_PREFIX, COMMAND_ROUTER, CommandResult};
use crate::common::context::Context;
use crate::common::website;
use crate::entities::bot;
use crate::models::performance::{NotUnderstood, PerformanceRequestArgs, PlayChanges};
use crate::models::privileges::Privileges;
use crate::models::scores::LastUserScore;
use crate::models::sessions::Session;
use crate::repositories::streams::StreamName;
use crate::usecases::{
    beatmaps, multiplayer, performance, presences, scores, sessions, spectators, streams,
    tillerino, user_reports, users,
};
use bancho_protocol::messages::server::{Alert, ChatMessage};
use bancho_protocol::structures::IrcMessage;
use bancho_service_macros::{FromCommandArgs, command};
use chrono::Utc;
use dedent::dedent;
use tracing::error;

#[command("help", forward_message = false)]
pub async fn help<C: Context>(_ctx: &C, sender: &Session) -> CommandResult {
    let mut response = "Available commands:\n".to_owned();
    for (name, cmd) in COMMAND_ROUTER.commands.iter() {
        match cmd.properties.required_privileges {
            Some(required_privileges) if sender.has_all_privileges(required_privileges) => {
                response.push_str(COMMAND_PREFIX);
                response.push_str(name);
                response.push('\n');
            }
            None => {
                response.push_str(COMMAND_PREFIX);
                response.push_str(name);
                response.push('\n');
            }
            _ => {}
        }
    }

    Ok(Some(response))
}

#[derive(Debug, FromCommandArgs)]
pub struct AlertUserArgs {
    pub username: String,
    pub message: String,
}

#[command(
    "alert",
    required_privileges = Privileges::AdminSendAlerts,
)]
pub async fn alert_user<C: Context>(
    ctx: &C,
    _sender: &Session,
    args: AlertUserArgs,
) -> CommandResult {
    let sessions = sessions::fetch_by_username(ctx, &args.username).await?;

    for session in sessions {
        let alert = Alert {
            message: &args.message,
        };
        streams::broadcast_message(ctx, StreamName::User(session.session_id), alert, None, None)
            .await?;
    }
    Ok(Some("Alert sent successfully.".to_owned()))
}

#[command(
    "alertall",
    required_privileges = Privileges::AdminSendAlerts,
)]
pub async fn alert_all<C: Context>(ctx: &C, _sender: &Session, message: String) -> CommandResult {
    let alert = Alert { message: &message };
    streams::broadcast_message(ctx, StreamName::Main, alert, None, None).await?;
    Ok(Some("Alert sent successfully.".to_owned()))
}

#[command(
    "announce",
    required_privileges = Privileges::AdminSendAlerts,
)]
pub async fn announce<C: Context>(ctx: &C, _sender: &Session, message: String) -> CommandResult {
    let msg = IrcMessage {
        sender_id: bot::BOT_ID as _,
        sender: bot::BOT_NAME,
        recipient: "#announce",
        text: &message,
    };
    streams::broadcast_message(ctx, StreamName::Main, ChatMessage(&msg), None, None).await?;
    Ok(Some("Announcement sent successfully.".to_owned()))
}

const MAX_ROLL: i32 = 1_000_000;

#[command("roll")]
pub async fn roll<C: Context>(_ctx: &C, sender: &Session, max_roll: Option<i32>) -> CommandResult {
    let max_roll = max_roll.unwrap_or(MAX_ROLL).min(MAX_ROLL).max(1);
    let result = rand::random_range(1..=max_roll);
    let response = format!("{} rolls {result} points!", sender.username);
    Ok(Some(response))
}

#[command("mirror", aliases = ["m"])]
pub async fn map_mirror<C: Context>(ctx: &C, sender: &Session) -> CommandResult {
    let mut beatmap_id = None;
    if let Some(match_id) = multiplayer::fetch_session_match_id(ctx, sender.session_id).await? {
        let mp_match = multiplayer::fetch_one(ctx, match_id).await?;
        beatmap_id = Some(mp_match.beatmap_id);
    } else if let Some(host_session_id) =
        spectators::fetch_spectating(ctx, sender.session_id).await?
    {
        let session = sessions::fetch_one(ctx, host_session_id).await?;
        let presence = presences::fetch_one(ctx, session.user_id).await?;
        beatmap_id = Some(presence.action.beatmap_id);
    }

    let (set_id, song_name) =
        match beatmap_id {
            Some(beatmap_id) => {
                let beatmap = beatmaps_service::fetch_by_id(beatmap_id).await?;
                (beatmap.beatmapset_id, beatmap.song_name)
            }
            None => match tillerino::fetch_last_np(ctx, sender.session_id).await? {
                Some(np) => (np.beatmap_set_id, np.beatmap_song_name),
                None => return Ok(Some(
                    "No map selected! Please use /np, spectate someone or join a multiplayer match"
                        .to_owned(),
                )),
            },
        };

    let mirrors = beatmaps::generate_mirror_links(set_id, &song_name);
    Ok(Some(mirrors.join("\n")))
}

#[command("with", aliases = ["w"])]
pub async fn pp_with<C: Context>(ctx: &C, sender: &Session, args: Option<String>) -> CommandResult {
    let changes = match args.unwrap_or_default().parse::<PlayChanges>() {
        Ok(changes) => changes,
        Err(NotUnderstood(word)) => {
            return Ok(Some(format!(
                "I don't understand \"{word}\". Example: !with HDDT 97% 500x 2m"
            )));
        }
    };
    let last_np = tillerino::fetch_last_np(ctx, sender.session_id).await?;
    match last_np {
        Some(last_np) => {
            let request = PerformanceRequestArgs::from(last_np).with(changes);
            Ok(Some(performance::fetch_pp_message(request).await?))
        }
        None => Ok(Some(
            "You haven't /np'ed a map yet! Please use /np".to_owned(),
        )),
    }
}

#[command("np", forward_message = false)]
pub async fn explain_np<C: Context>(_ctx: &C, _sender: &Session) -> CommandResult {
    let explanation = "Type /np instead, with a slash: it tells me your map. In a private message to me, I'll answer with its pp.";
    Ok(Some(explanation.to_owned()))
}

#[command("last", aliases = ["r", "rs", "recent"])]
pub async fn last_user_score<C: Context>(ctx: &C, sender: &Session) -> CommandResult {
    let last_score = scores::fetch_last_user_score(ctx, sender.user_id).await?;
    let full_combo_pp = scores::fetch_full_combo_pp(&last_score)
        .await
        .unwrap_or_else(|e| {
            error!("Failed to calculate the pp of a full combo: {e:?}");
            None
        });
    let beatmap_link = website::get_beatmap_link(last_score.beatmap_id);
    let response = last_score_message(&sender.username, &last_score, &beatmap_link, full_combo_pp);
    // So that !with is about this play
    tillerino::save_play(ctx, sender.session_id, last_score).await?;
    Ok(Some(response))
}

fn last_score_message(
    username: &str,
    score: &LastUserScore,
    beatmap_link: &str,
    full_combo_pp: Option<f32>,
) -> String {
    let misses = match score.miss_count {
        1 => "1 miss".to_owned(),
        count => format!("{count} misses"),
    };
    let mut message = format!(
        "{username} | [{beatmap_link} {}] {} | {} | {}/{}x | {misses} | {:.2}%",
        score.song_name,
        score.mods,
        score.outcome(),
        score.max_combo,
        score.beatmap_max_combo,
        score.accuracy,
    );
    let pp = score
        .is_pass()
        .then(|| format!("{:.2}pp", score.performance));
    let pp_if_fc = full_combo_pp.map(|pp| format!("{pp:.2}pp if FC"));
    match (pp, pp_if_fc) {
        (Some(pp), Some(pp_if_fc)) => message.push_str(&format!(" | {pp} ({pp_if_fc})")),
        (Some(pp), None) | (None, Some(pp)) => message.push_str(&format!(" | {pp}")),
        (None, None) => {}
    }
    message
}

#[derive(Debug, FromCommandArgs)]
pub struct ReportUserArgs {
    pub username: String,
    pub reason: String,
}

#[command("report", forward_message = false)]
pub async fn report_user<C: Context>(
    ctx: &C,
    sender: &Session,
    args: ReportUserArgs,
) -> CommandResult {
    let user = users::fetch_one_by_username_safe(ctx, &args.username).await?;
    user_reports::create(ctx, sender.user_id, user.user_id, args.reason).await?;
    Ok(Some("Report successful!".to_owned()))
}

#[command("overwrite")]
pub async fn overwrite_best_score_with_last<C: Context>(
    ctx: &C,
    sender: &Session,
) -> CommandResult {
    let previous_overwrite = users::fetch_previous_overwrite(ctx, sender.user_id).await?;
    if previous_overwrite.is_none() {
        users::unlock_overwrite(ctx, sender.user_id).await?;
        let warning = dedent!(
            r#"
            Since this is your first time using this command, I'll give a brief description.
            This command allows you to force your most recent score to overwrite any previous scores you had on the map.
            For example, say you just set some cool EZ score but you already had a nomod fc, and it didnt overwrite, you can use this to force it to overwrite the previous score.
            The command has now been unlocked.
        "#
        );
        return Ok(Some(warning.to_owned()));
    }

    let previous_overwrite_timestamp = previous_overwrite.unwrap();
    let now_timestamp = Utc::now().timestamp();
    let time_since_overwrite = now_timestamp - previous_overwrite_timestamp;
    if time_since_overwrite < 30 {
        return Ok(Some(
            "You can only use this command once every 30 seconds.".to_owned(),
        ));
    }

    scores::overwrite_best_score_with_last_score(ctx, sender.user_id).await?;
    Ok(Some("Best score overwritten successfully!".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::scores::ScoreStatus;
    use bancho_protocol::structures::{Mode, Mods};

    fn score(mode: Mode, status: ScoreStatus, hits: [i16; 4], accuracy: f32) -> LastUserScore {
        let [count_300, count_100, count_50, miss_count] = hits;
        LastUserScore {
            score_id: 1,
            user_id: 1,
            mode,
            mods: Mods::Hidden,
            score: 0,
            performance: 120.5,
            max_combo: 300,
            accuracy,
            time: 0,
            status,
            count_300,
            count_100,
            count_50,
            miss_count,
            beatmap_id: 75,
            beatmap_set_id: 1,
            beatmap_md5: String::new(),
            song_name: "Artist - Song [Normal]".to_owned(),
            beatmap_max_combo: 314,
        }
    }

    #[test]
    fn grades_passes_like_score_service() {
        for (mode, hits, accuracy, grade) in [
            (Mode::Standard, [100, 0, 0, 0], 100.0, "SS"),
            (Mode::Standard, [95, 5, 0, 0], 96.67, "S"),
            (Mode::Standard, [95, 3, 2, 0], 96.33, "A"),
            (Mode::Standard, [95, 4, 0, 1], 96.33, "A"),
            (Mode::Taiko, [75, 25, 0, 0], 87.5, "B"),
            (Mode::Standard, [70, 20, 0, 10], 76.67, "C"),
            (Mode::Standard, [50, 50, 0, 0], 66.67, "D"),
            (Mode::Catch, [99, 0, 0, 1], 99.0, "S"),
            (Mode::Catch, [95, 0, 0, 5], 95.0, "A"),
            (Mode::Mania, [100, 0, 0, 0], 100.0, "SS"),
            (Mode::Mania, [90, 5, 0, 5], 85.0, "B"),
        ] {
            let outcome = score(mode, ScoreStatus::Passed, hits, accuracy).outcome();
            assert_eq!(outcome, grade, "{mode:?} {hits:?}");
        }
    }

    #[test]
    fn shows_how_the_last_play_went() {
        let message = |status, full_combo_pp| {
            let score = score(Mode::Standard, status, [95, 4, 0, 1], 96.33);
            last_score_message("p", &score, "https://x/b/75", full_combo_pp)
        };
        assert_eq!(
            message(ScoreStatus::RankedScore, Some(150.0)),
            "p | [https://x/b/75 Artist - Song [Normal]] +HD | A | 300/314x | 1 miss | 96.33% | 120.50pp (150.00pp if FC)",
        );
        assert_eq!(
            message(ScoreStatus::Quit, None),
            "p | [https://x/b/75 Artist - Song [Normal]] +HD | Quit | 300/314x | 1 miss | 96.33%",
        );
        assert_eq!(
            message(ScoreStatus::Failed, Some(150.0)),
            "p | [https://x/b/75 Artist - Song [Normal]] +HD | Failed | 300/314x | 1 miss | 96.33% | 150.00pp if FC",
        );
        assert_eq!(
            message(ScoreStatus::Unranked, None),
            "p | [https://x/b/75 Artist - Song [Normal]] +HD | A | 300/314x | 1 miss | 96.33% | 120.50pp",
        );
    }
}
