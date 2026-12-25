use crate::common::error::{AppError, ServiceResult};
use crate::common::state::AppState;
use crate::entities::bot;
use crate::models::users::User;
use crate::repositories::streams::StreamName;
use crate::usecases::{presences, sessions, streams, users};
use bancho_protocol::messages::server::ChatMessage;
use bancho_protocol::structures::IrcMessage;
use redis::Msg;
use tracing::info;

pub async fn handle(ctx: AppState, msg: Msg) -> ServiceResult<()> {
    let user_id: i64 = msg.get_payload()?;
    info!(user_id, "Handling unban event for user");

    let user = users::fetch_one(&ctx, user_id).await?;
    if user.privileges.is_publicly_visible() {
        let sessions = sessions::fetch_by_user_id(&ctx, user.user_id).await?;
        let unrestriction_notification = unrestriction_message(&user.username);
        for mut session in sessions {
            session.privileges = user.privileges;
            let session = sessions::update(&ctx, session).await?;

            streams::broadcast_message(
                &ctx,
                StreamName::User(session.session_id),
                ChatMessage(&unrestriction_notification),
                None,
                None,
            )
            .await?;
        }
        show_to_everyone(&ctx, &user).await?;
    }

    info!(user_id, "Successfully handled unban event for user");
    Ok(())
}

async fn show_to_everyone(ctx: &AppState, user: &User) -> ServiceResult<()> {
    let mut presence = match presences::fetch_one(ctx, user.user_id).await {
        Ok(presence) => presence,
        Err(AppError::PresencesNotFound) => return Ok(()),
        Err(e) => return Err(e),
    };
    presence.privileges = user.privileges.to_bancho();
    let presence = presences::update(ctx, presence).await?;
    streams::broadcast_data(ctx, StreamName::Main, &presence.user_panel(), None, None).await
}

pub const fn unrestriction_message(recipient: &str) -> IrcMessage<'_> {
    IrcMessage {
        recipient,
        sender: bot::BOT_NAME,
        sender_id: bot::BOT_ID as _,
        text: "Your account is now unrestricted.",
    }
}
