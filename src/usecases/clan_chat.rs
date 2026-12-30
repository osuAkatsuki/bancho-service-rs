use crate::common::context::Context;
use crate::common::error::ServiceResult;
use crate::entities::channels::{CLAN_CHANNEL, ChannelName};
use crate::models::sessions::Session;
use crate::repositories::streams::StreamName;
use crate::usecases::{channels, sessions, streams, users};
use bancho_protocol::messages::server::{ChannelJoinSuccess, ChannelKick};
use uuid::Uuid;

/// Opens the chat of the clan that a player is in now in all of their games, and closes that of any other.
pub async fn move_player_to_current_clan<C: Context>(ctx: &C, user_id: i64) -> ServiceResult<()> {
    let clan_id = users::fetch_clan_id(ctx, user_id).await?;
    for session in sessions::fetch_by_user_id(ctx, user_id).await? {
        let joined = fetch_joined_clans(ctx, session.session_id).await?;
        move_session(ctx, &session, &joined, clan_id).await?;
    }
    Ok(())
}

/// Moves a game from the chat of a clan that its player left to that of the clan they are in now, if any. Returns
/// whether it had to. A game in no clan's chat stays as it is, because its player can have closed the chat.
pub async fn move_from_former_clan<C: Context>(ctx: &C, session: &Session) -> ServiceResult<bool> {
    let joined = fetch_joined_clans(ctx, session.session_id).await?;
    if joined.is_empty() {
        return Ok(false);
    }

    let clan_id = users::fetch_clan_id(ctx, session.user_id).await?;
    if joined.iter().all(|joined_id| Some(*joined_id) == clan_id) {
        return Ok(false);
    }
    move_session(ctx, session, &joined, clan_id).await?;
    Ok(true)
}

/// Leaves the clan chat that a game is in, also if its player isn't in that clan anymore.
pub async fn leave<C: Context>(ctx: &C, session_id: Uuid) -> ServiceResult<()> {
    for clan_id in fetch_joined_clans(ctx, session_id).await? {
        channels::leave(ctx, session_id, ChannelName::Clan(clan_id)).await?;
    }
    Ok(())
}

async fn move_session<C: Context>(
    ctx: &C,
    session: &Session,
    joined: &[i64],
    clan_id: Option<i64>,
) -> ServiceResult<()> {
    for former_id in joined
        .iter()
        .filter(|joined_id| Some(**joined_id) != clan_id)
    {
        channels::leave(ctx, session.session_id, ChannelName::Clan(*former_id)).await?;
    }

    let session_stream = StreamName::User(session.session_id);
    match clan_id {
        Some(clan_id) if !joined.contains(&clan_id) => {
            channels::join(ctx, session, ChannelName::Clan(clan_id)).await?;
            let opened = ChannelJoinSuccess { name: CLAN_CHANNEL };
            streams::broadcast_message(ctx, session_stream, opened, None, None).await
        }
        None if !joined.is_empty() => {
            let closed = ChannelKick { name: CLAN_CHANNEL };
            streams::broadcast_message(ctx, session_stream, closed, None, None).await
        }
        _ => Ok(()),
    }
}

async fn fetch_joined_clans<C: Context>(ctx: &C, session_id: Uuid) -> ServiceResult<Vec<i64>> {
    let mut clan_ids = vec![];
    for channel in channels::fetch_joined(ctx, session_id).await? {
        if let ChannelName::Clan(clan_id) = ChannelName::from_key(&channel)? {
            clan_ids.push(clan_id);
        }
    }
    Ok(clan_ids)
}
