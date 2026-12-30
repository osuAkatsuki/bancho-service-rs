use crate::common::context::Context;
use crate::common::error::ServiceResult;
use crate::usecases::{clan_chat, sessions};
use tracing::{error, info};

/// Takes players out of the chats of clans that they left. They usually are already, but redis doesn't keep the event
/// that tells of it if the pubsub daemon is down.
pub async fn cleanup_clan_chats<C: Context>(ctx: &C) -> ServiceResult<()> {
    for session in sessions::fetch_all(ctx).await? {
        let session_id = session.session_id.to_string();
        let user_id = session.user_id;
        match clan_chat::move_from_former_clan(ctx, &session).await {
            Ok(true) => info!(session_id, user_id, "Left the chat of a former clan."),
            Ok(false) => {}
            Err(e) => error!(session_id, user_id, "Failed to clean up clan chat: {e:?}"),
        }
    }
    Ok(())
}
