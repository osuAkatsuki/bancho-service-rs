use crate::adapters::beatmaps_service;
use crate::commands::{COMMAND_PREFIX, COMMAND_ROUTER, CommandResult};
use crate::common::context::Context;
use crate::entities::bot;
use crate::models::performance::{NotUnderstood, PerformanceRequestArgs, PlayChanges};
use crate::models::privileges::Privileges;
use crate::models::sessions::Session;
use crate::repositories::streams::StreamName;
use crate::settings::AppSettings;
use crate::usecases::{
    beatmaps, multiplayer, performance, presences, scores, sessions, spectators, streams,
    tillerino, user_reports, users,
};
use bancho_protocol::messages::server::{Alert, ChatMessage};
use bancho_protocol::structures::IrcMessage;
use bancho_service_macros::{FromCommandArgs, command};
use chrono::Utc;
use dedent::dedent;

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
    let settings = AppSettings::get();
    let response = format!(
        "{} | [{}/b/{} {}] {} | {}/{} {:.2}% {:.2}pp",
        sender.username,
        settings.frontend_base_url,
        last_score.beatmap_id,
        last_score.song_name,
        last_score.mods,
        last_score.max_combo,
        last_score.beatmap_max_combo,
        last_score.accuracy,
        last_score.performance,
    );
    Ok(Some(response))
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
