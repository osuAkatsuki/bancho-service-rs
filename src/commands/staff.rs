use crate::adapters::discord;
use crate::commands::CommandResult;
use crate::common::context::Context;
use crate::common::website;
use crate::entities::news::NewsKind;
use crate::models::bancho::LoginError;
use crate::models::beatmaps::RankedStatus;
use crate::models::privileges::Privileges;
use crate::models::sessions::Session;
use crate::repositories::streams::StreamName;
use crate::usecases::{badges, beatmaps, news, sessions, streams, tillerino, users};
use bancho_protocol::messages::server::LoginResult;
use bancho_service_macros::{FromCommandArgs, command};
use std::time::Duration;

/// The answer to a staff member who tries to act on someone with staff privileges that they lack.
const OUTRANKED: &str =
    "You can't do this to a player who has staff privileges that you don't have.";

#[derive(Debug, FromCommandArgs)]
pub struct EditMapArgs {
    pub action: String,
    pub scope: String,
}

#[command(
    "map",
    required_privileges = Privileges::AdminManageBeatmaps,
)]
pub async fn edit_map<C: Context>(ctx: &C, sender: &Session, args: EditMapArgs) -> CommandResult {
    const RANKED_STATUS_MODIFICATIONS: [(&str, RankedStatus); 3] = [
        ("rank", RankedStatus::Ranked),
        ("unrank", RankedStatus::Pending),
        ("love", RankedStatus::Loved),
    ];

    let new_status = match RANKED_STATUS_MODIFICATIONS
        .iter()
        .find(|(action, _)| action == &args.action)
    {
        Some((_, status)) => *status,
        None => {
            let reply =
                format!("Invalid action! Valid actions are: {RANKED_STATUS_MODIFICATIONS:?}");
            return Ok(Some(reply));
        }
    };

    // Ranking and loving are announced in the news feed; unranking is not.
    let news_kind = match new_status {
        RankedStatus::Ranked => Some(NewsKind::Ranked),
        RankedStatus::Loved => Some(NewsKind::Loved),
        _ => None,
    };

    let last_np = match tillerino::fetch_last_np(ctx, sender.session_id).await? {
        Some(np) => np,
        None => {
            return Ok(Some("Please /np a map first!".to_owned()));
        }
    };

    match args.scope.as_str() {
        "map" => {
            let (beatmap, previous_status) =
                beatmaps::change_map_status(ctx, last_np.beatmap_id, new_status, sender.user_id)
                    .await?;
            let _ = discord::send_ranked_maps_embed(
                &beatmap,
                previous_status,
                &sender.username,
                sender.user_id,
            )
            .await;
            if let Some(kind) = news_kind
                && previous_status != new_status
            {
                let _ = news::create_map_news(ctx, kind, &beatmap, sender.user_id).await;
            }
            Ok(Some(map_status_answer(
                new_status,
                previous_status,
                &beatmap.song_name,
            )))
        }
        "set" => {
            // change_set_status returns only the difficulties whose status changed.
            let changed_beatmaps: Vec<_> = beatmaps::change_set_status(
                ctx,
                last_np.beatmap_set_id,
                new_status,
                sender.user_id,
            )
            .await?
            .collect();
            for (beatmap, previous_status) in &changed_beatmaps {
                let _ = discord::send_ranked_maps_embed(
                    beatmap,
                    *previous_status,
                    &sender.username,
                    sender.user_id,
                )
                .await;
            }
            if let Some(kind) = news_kind
                && let Some((beatmap, _)) = changed_beatmaps.first()
            {
                let _ = news::create_set_news(
                    ctx,
                    kind,
                    beatmap,
                    changed_beatmaps.len(),
                    sender.user_id,
                )
                .await;
            }
            Ok(Some(set_status_answer(
                new_status,
                &last_np.beatmap_song_name,
                changed_beatmaps.len(),
            )))
        }
        _ => {
            let reply = format!("Invalid scope! Valid scopes are: map, set");
            return Ok(Some(reply));
        }
    }
}

/// The answer to `!map ACTION map`, such as "Ranked: Artist - Title [Insane]".
fn map_status_answer(
    new_status: RankedStatus,
    previous_status: RankedStatus,
    song_name: &str,
) -> String {
    let (changed, unchanged) = status_names(new_status);
    match previous_status == new_status {
        true => format!("Already {unchanged}: {song_name}"),
        false => format!("{changed}: {song_name}"),
    }
}

/// The answer to `!map ACTION set`, such as "Ranked: Artist - Title (4 difficulties changed)",
/// which names the set after `song_name`, the name of one of its difficulties.
fn set_status_answer(new_status: RankedStatus, song_name: &str, changed_count: usize) -> String {
    let (changed, unchanged) = status_names(new_status);
    let set_name = news::song_name_without_version(song_name);
    match changed_count {
        0 => format!("Already {unchanged}: {set_name} (all difficulties)"),
        1 => format!("{changed}: {set_name} (1 difficulty changed)"),
        n => format!("{changed}: {set_name} ({n} difficulties changed)"),
    }
}

/// A status's name at the start of an answer and after "Already".
fn status_names(status: RankedStatus) -> (&'static str, &'static str) {
    match status {
        RankedStatus::Pending => ("Unranked", "unranked"),
        RankedStatus::Ranked => ("Ranked", "ranked"),
        RankedStatus::Approved => ("Approved", "approved"),
        RankedStatus::Qualified => ("Qualified", "qualified"),
        RankedStatus::Loved => ("Loved", "loved"),
    }
}

/// The answer to a beatmap nominator's /np that names no readable map, which leaves `!map`
/// acting on `last_song_name`, the map of their last readable /np or play.
pub fn unreadable_np_answer(last_song_name: Option<&str>) -> String {
    match last_song_name {
        Some(song_name) => {
            format!("Couldn't read the map from this /np. !map still points to: {song_name}")
        }
        None => "Couldn't read the map from this /np, and !map has no earlier map yet.".to_owned(),
    }
}

#[derive(Debug, FromCommandArgs)]
pub struct AddBNArgs {
    pub safe_username: String,
}

#[command(
    "addbn",
    required_privileges = Privileges::AdminManageNominators,
)]
pub async fn add_bn<C: Context>(ctx: &C, sender: &Session, args: AddBNArgs) -> CommandResult {
    let target_user = users::fetch_one_by_username_safe(ctx, &args.safe_username).await?;

    // Add BN privileges
    let new_privileges = target_user.privileges
        | Privileges::AdminManageBeatmaps
        | Privileges::Donator
        | Privileges::AkatsukiPlus;

    users::update_user_privileges(ctx, target_user.user_id, new_privileges).await?;

    // Update all user sessions
    let target_sessions = sessions::fetch_by_username(ctx, &args.safe_username).await?;
    for session in target_sessions {
        let mut updated_session = session;
        updated_session.privileges = new_privileges;
        sessions::update(ctx, updated_session).await?;
    }

    // Add BN badge
    badges::add_user_badge(ctx, target_user.user_id, "Beatmap Nomination").await?;

    // Set donor expiry to permanent (2147483647 = max i32)
    users::update_donor_expiry(ctx, target_user.user_id, 2147483647).await?;
    // Staff can take it away, and becoming a BN doesn't undo that.
    if !target_user.privileges.contains(Privileges::AkatsukiPlus) {
        users::allow_custom_badge(ctx, target_user.user_id).await?;
    }

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user.user_id);
    let log_message = format!(
        "[{}]({}) has given BN to [{}]({}).",
        sender.username, sender_profile, target_user.username, target_profile
    );
    let _ = discord::send_logs_purple_embed("BN Added", &log_message, None).await;

    let osu_format_reply = format!(
        "[{} {}] has been given BN",
        target_profile, target_user.username
    );
    Ok(Some(osu_format_reply))
}

#[derive(Debug, FromCommandArgs)]
pub struct RemoveBNArgs {
    pub safe_username: String,
}

#[command(
    "removebn",
    required_privileges = Privileges::AdminManageNominators,
)]
pub async fn remove_bn<C: Context>(ctx: &C, sender: &Session, args: RemoveBNArgs) -> CommandResult {
    let target_user = users::fetch_one_by_username_safe(ctx, &args.safe_username).await?;
    if !sender.privileges.may_act_on(target_user.privileges) {
        return Ok(Some(OUTRANKED.to_owned()));
    }

    // Remove BN privileges
    let new_privileges = target_user.privileges
        & !Privileges::AdminManageBeatmaps
        & !Privileges::Donator
        & !Privileges::AkatsukiPlus;

    users::update_user_privileges(ctx, target_user.user_id, new_privileges).await?;

    // Update all user sessions
    let target_sessions = sessions::fetch_by_username(ctx, &target_user.username).await?;
    for session in target_sessions {
        let mut updated_session = session;
        updated_session.privileges = new_privileges;
        sessions::update(ctx, updated_session).await?;
    }

    // Remove BN badge
    badges::remove_user_badge(ctx, target_user.user_id, "Beatmap Nomination").await?;

    // Set donor expiry to 0 (expired)
    users::update_donor_expiry(ctx, target_user.user_id, 0).await?;

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user.user_id);
    let log_message = format!(
        "[{}]({}) has removed BN from [{}]({}).",
        sender.username, sender_profile, target_user.username, target_profile
    );
    let _ = discord::send_logs_purple_embed("BN Removed", &log_message, None).await;

    let osu_format_reply = format!(
        "[{} {}] has been removed from BN",
        target_profile, target_user.username
    );
    Ok(Some(osu_format_reply))
}

#[derive(Debug, FromCommandArgs)]
pub struct KickArgs {
    pub safe_username: String,
    pub reason: String,
}

#[command(
    "kick",
    required_privileges = Privileges::AdminKickUsers,
)]
pub async fn kick<C: Context>(ctx: &C, sender: &Session, args: KickArgs) -> CommandResult {
    let mut target_sessions = sessions::fetch_by_username(ctx, &args.safe_username)
        .await?
        .peekable();
    let target_user_id = match target_sessions.peek() {
        Some(session) if !sender.privileges.may_act_on(session.privileges) => {
            return Ok(Some(OUTRANKED.to_owned()));
        }
        Some(session) => session.user_id,
        None => return Ok(Some("Target not online.".to_owned())),
    };

    for session in target_sessions {
        sessions::delete(ctx, &session).await?;
    }

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user_id);
    let log_message = format!(
        "[{}]({}) has kicked [{}]({}) for: {}",
        sender.username, sender_profile, args.safe_username, target_profile, args.reason
    );
    let _ = discord::send_logs_purple_embed("User Kicked", &log_message, None).await;

    let osu_format_reply = format!(
        "[{} {}] has been kicked from the server",
        target_profile, args.safe_username
    );
    Ok(Some(osu_format_reply))
}

#[derive(Debug, FromCommandArgs)]
pub struct BanArgs {
    pub safe_username: String,
    pub reason: String,
}

#[command(
    "ban",
    required_privileges = Privileges::AdminManageBans,
)]
pub async fn ban_user<C: Context>(ctx: &C, sender: &Session, args: BanArgs) -> CommandResult {
    let target_user = users::fetch_one_by_username_safe(ctx, &args.safe_username).await?;
    if !sender.privileges.may_act_on(target_user.privileges) {
        return Ok(Some(OUTRANKED.to_owned()));
    }

    // Ban the user (remove login privileges)
    users::ban_user(ctx, target_user.user_id).await?;

    // Send ban packet to online sessions
    let target_sessions = sessions::fetch_by_username(ctx, &target_user.username).await?;
    for session in target_sessions {
        let ban_packet = LoginResult {
            user_id: LoginError::Banned as i32,
        };
        streams::broadcast_message(
            ctx,
            StreamName::User(session.session_id),
            ban_packet,
            None,
            None,
        )
        .await?;
    }

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user.user_id);
    let log_message = format!(
        "[{}]({}) has banned [{}]({}) for: {}",
        sender.username, sender_profile, target_user.username, target_profile, args.reason
    );
    let _ = discord::send_logs_red_embed("User Banned", &log_message, None).await;

    let osu_format_reply = format!(
        "[{} {}] has been banned",
        target_profile, target_user.username
    );
    Ok(Some(osu_format_reply))
}

#[derive(Debug, FromCommandArgs)]
pub struct UnbanArgs {
    pub safe_username: String,
    pub reason: String,
}

#[command(
    "unban",
    required_privileges = Privileges::AdminManageBans,
)]
pub async fn unban_user<C: Context>(ctx: &C, sender: &Session, args: UnbanArgs) -> CommandResult {
    let target_user = users::fetch_one_by_username_safe(ctx, &args.safe_username).await?;
    users::unban_user(ctx, target_user.user_id).await?;

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user.user_id);
    let log_message = format!(
        "[{}]({}) has unbanned [{}]({}) for: {}",
        sender.username, sender_profile, target_user.username, target_profile, args.reason
    );
    let _ = discord::send_logs_blue_embed("User Unbanned", &log_message, None).await;

    let osu_format_reply = format!(
        "[{} {}] has been unbanned",
        target_profile, target_user.username
    );
    Ok(Some(osu_format_reply))
}

#[derive(Debug, FromCommandArgs)]
pub struct RestrictArgs {
    pub safe_username: String,
    pub reason: String,
}

#[command(
    "restrict",
    required_privileges = Privileges::AdminManageBans,
)]
pub async fn restrict_user<C: Context>(
    ctx: &C,
    sender: &Session,
    args: RestrictArgs,
) -> CommandResult {
    let target_user = users::fetch_one_by_username_safe(ctx, &args.safe_username).await?;
    if !sender.privileges.may_act_on(target_user.privileges) {
        return Ok(Some(OUTRANKED.to_owned()));
    }

    // Restrict the user (remove publicly visible privileges)
    users::restrict_user(ctx, target_user.user_id).await?;

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user.user_id);
    let log_message = format!(
        "[{}]({}) has restricted [{}]({}) for: {}",
        sender.username, sender_profile, target_user.username, target_profile, args.reason
    );
    let _ = discord::send_logs_red_embed("User Restricted", &log_message, None).await;
    let osu_format_reply = format!(
        "[{} {}] has been restricted for: {}",
        target_profile, target_user.username, args.reason
    );
    Ok(Some(osu_format_reply))
}

#[derive(Debug, FromCommandArgs)]
pub struct UnrestrictArgs {
    pub safe_username: String,
    pub reason: String,
}

#[command(
    "unrestrict",
    required_privileges = Privileges::AdminManageBans,
)]
pub async fn unrestrict_user<C: Context>(
    ctx: &C,
    sender: &Session,
    args: UnrestrictArgs,
) -> CommandResult {
    let target_user = users::fetch_one_by_username_safe(ctx, &args.safe_username).await?;

    // Unrestrict the user (restore publicly visible privileges)
    users::unrestrict_user(ctx, target_user.user_id).await?;

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user.user_id);
    let log_message = format!(
        "[{}]({}) has unrestricted [{}]({}) for: {}",
        sender.username, sender_profile, target_user.username, target_profile, args.reason
    );
    let _ = discord::send_logs_blue_embed("User Unrestricted", &log_message, None).await;

    let osu_format_reply = format!(
        "[{} {}] has been unrestricted",
        target_profile, target_user.username
    );
    Ok(Some(osu_format_reply))
}

#[derive(Debug, FromCommandArgs)]
pub struct FreezeArgs {
    pub safe_username: String,
    pub reason: String,
}

#[command(
    "freeze",
    required_privileges = Privileges::AdminFreezeUsers,
)]
pub async fn freeze_user<C: Context>(ctx: &C, sender: &Session, args: FreezeArgs) -> CommandResult {
    let target_user = users::fetch_one_by_username_safe(ctx, &args.safe_username).await?;
    if !sender.privileges.may_act_on(target_user.privileges) {
        return Ok(Some(OUTRANKED.to_owned()));
    }

    // Check if user is already frozen
    if target_user.frozen {
        return Ok(Some("That user is already frozen.".to_owned()));
    }

    // Freeze the user
    users::freeze_user(ctx, target_user.user_id, &args.reason).await?;

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user.user_id);
    let log_message = format!(
        "[{}]({}) has frozen [{}]({}) for: {}",
        sender.username, sender_profile, target_user.username, target_profile, args.reason
    );
    let _ = discord::send_logs_red_embed("User Frozen", &log_message, None).await;

    let osu_format_reply = format!(
        "[{} {}] has been frozen",
        target_profile, target_user.username
    );
    Ok(Some(osu_format_reply))
}

#[derive(Debug, FromCommandArgs)]
pub struct UnfreezeArgs {
    pub safe_username: String,
    pub reason: String,
}

#[command(
    "unfreeze",
    required_privileges = Privileges::AdminFreezeUsers,
)]
pub async fn unfreeze_user<C: Context>(
    ctx: &C,
    sender: &Session,
    args: UnfreezeArgs,
) -> CommandResult {
    let target_user = users::fetch_one_by_username_safe(ctx, &args.safe_username).await?;

    // Check if user is frozen
    if !target_user.frozen {
        return Ok(Some("That user is not frozen.".to_owned()));
    }

    // Unfreeze the user
    users::unfreeze_user(ctx, target_user.user_id).await?;

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user.user_id);
    let log_message = format!(
        "[{}]({}) has unfrozen [{}]({}) for: {}",
        sender.username, sender_profile, target_user.username, target_profile, args.reason
    );
    let _ = discord::send_logs_blue_embed("User Unfrozen", &log_message, None).await;

    let osu_format_reply = format!(
        "[{} {}] has been unfrozen",
        target_profile, target_user.username
    );
    Ok(Some(osu_format_reply))
}

#[derive(Debug, FromCommandArgs)]
pub struct WhitelistArgs {
    pub safe_username: String,
    pub bit: i32,
    pub reason: String,
}

#[command(
    "whitelist",
    required_privileges = Privileges::AdminManageUsers,
)]
pub async fn whitelist_user<C: Context>(
    ctx: &C,
    sender: &Session,
    args: WhitelistArgs,
) -> CommandResult {
    if !(0..=7).contains(&args.bit) {
        return Ok(Some("Invalid bit.".to_owned()));
    }

    let target_user = users::fetch_one_by_username_safe(ctx, &args.safe_username).await?;
    if !sender.privileges.may_act_on(target_user.privileges) {
        return Ok(Some(OUTRANKED.to_owned()));
    }

    // Update whitelist status
    users::update_user_whitelist(ctx, target_user.user_id, args.bit).await?;

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user.user_id);
    let log_message = format!(
        "[{}]({}) has set [{}]({})'s whitelist status to {} for: {}",
        sender.username,
        sender_profile,
        target_user.username,
        target_profile,
        args.bit,
        args.reason
    );
    let _ = discord::send_logs_blue_embed("Whitelist Updated", &log_message, None).await;

    let osu_format_reply = format!(
        "[{} {}]'s whitelist status has been set to {}",
        target_profile, target_user.username, args.bit
    );
    Ok(Some(osu_format_reply))
}

#[derive(Debug, FromCommandArgs)]
pub struct SilenceArgs {
    pub safe_username: String,
    pub duration: Duration,
    pub reason: String,
}

#[command(
    "silence",
    required_privileges = Privileges::AdminSilenceUsers,
)]
pub async fn silence_user<C: Context>(
    ctx: &C,
    sender: &Session,
    args: SilenceArgs,
) -> CommandResult {
    let target_user = users::fetch_one_by_username_safe(ctx, &args.safe_username).await?;
    if !sender.privileges.may_act_on(target_user.privileges) {
        return Ok(Some(OUTRANKED.to_owned()));
    }

    // Silence the user
    users::silence_user(
        ctx,
        target_user.user_id,
        &args.reason,
        args.duration.as_secs() as i64,
    )
    .await?;

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user.user_id);
    let log_message = format!(
        "[{}]({}) has silenced [{}]({}) for: {}",
        sender.username, sender_profile, target_user.username, target_profile, args.reason
    );
    let _ = discord::send_logs_red_embed("User Silenced", &log_message, None).await;

    let osu_format_reply = format!(
        "[{} {}] has been silenced for: {}",
        target_profile, target_user.username, args.reason
    );
    Ok(Some(osu_format_reply))
}

#[derive(Debug, FromCommandArgs)]
pub struct UnsilenceArgs {
    pub safe_username: String,
    pub reason: String,
}

#[command(
    "unsilence",
    required_privileges = Privileges::AdminSilenceUsers,
)]
pub async fn unsilence_user<C: Context>(
    ctx: &C,
    sender: &Session,
    args: UnsilenceArgs,
) -> CommandResult {
    let target_user = users::fetch_one_by_username_safe(ctx, &args.safe_username).await?;

    // Unsilence the user
    users::silence_user(ctx, target_user.user_id, "", 0).await?;

    let sender_profile = website::get_profile_link(sender.user_id);
    let target_profile = website::get_profile_link(target_user.user_id);
    let log_message = format!(
        "[{}]({}) has unsilenced [{}]({}) for: {}",
        sender.username, sender_profile, target_user.username, target_profile, args.reason
    );
    let _ = discord::send_logs_blue_embed("User Unsilenced", &log_message, None).await;

    let osu_format_reply = format!(
        "[{} {}]'s silence has been reset",
        target_profile, target_user.username
    );
    Ok(Some(osu_format_reply))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_changed_map() {
        assert_eq!(
            map_status_answer(
                RankedStatus::Ranked,
                RankedStatus::Pending,
                "Artist - Title [Insane]"
            ),
            "Ranked: Artist - Title [Insane]"
        );
    }

    #[test]
    fn names_a_map_that_already_had_the_status() {
        assert_eq!(
            map_status_answer(
                RankedStatus::Loved,
                RankedStatus::Loved,
                "Artist - Title [Insane]"
            ),
            "Already loved: Artist - Title [Insane]"
        );
    }

    #[test]
    fn calls_pending_unranked() {
        assert_eq!(
            map_status_answer(
                RankedStatus::Pending,
                RankedStatus::Ranked,
                "Artist - Title [Insane]"
            ),
            "Unranked: Artist - Title [Insane]"
        );
    }

    #[test]
    fn names_a_set_with_one_changed_difficulty() {
        assert_eq!(
            set_status_answer(RankedStatus::Ranked, "Artist - Title [Easy]", 1),
            "Ranked: Artist - Title (1 difficulty changed)"
        );
    }

    #[test]
    fn names_a_set_with_several_changed_difficulties() {
        assert_eq!(
            set_status_answer(RankedStatus::Loved, "Artist - Title [Easy]", 4),
            "Loved: Artist - Title (4 difficulties changed)"
        );
    }

    #[test]
    fn names_a_set_that_already_had_the_status() {
        assert_eq!(
            set_status_answer(RankedStatus::Ranked, "Artist - Title [Easy]", 0),
            "Already ranked: Artist - Title (all difficulties)"
        );
    }

    #[test]
    fn keeps_brackets_of_the_title_in_a_set_name() {
        assert_eq!(
            set_status_answer(RankedStatus::Ranked, "Artist - Title [TV Size] [Hard]", 2),
            "Ranked: Artist - Title [TV Size] (2 difficulties changed)"
        );
    }

    #[test]
    fn names_the_map_an_unreadable_np_leaves_as_target() {
        assert_eq!(
            unreadable_np_answer(Some("Artist - Title [Insane]")),
            "Couldn't read the map from this /np. !map still points to: Artist - Title [Insane]"
        );
    }

    #[test]
    fn says_when_an_unreadable_np_leaves_no_target() {
        assert_eq!(
            unreadable_np_answer(None),
            "Couldn't read the map from this /np, and !map has no earlier map yet."
        );
    }
}
