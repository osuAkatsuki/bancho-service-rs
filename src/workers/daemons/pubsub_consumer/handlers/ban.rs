use crate::common::error::ServiceResult;
use crate::common::state::AppState;
use crate::usecases::{sessions, users};
use redis::Msg;
use tracing::{error, info};

/// Logs the player out everywhere. If they may still log in, their game does so by itself, as a restricted player.
pub async fn handle(ctx: AppState, msg: Msg) -> ServiceResult<()> {
    let user_id: i64 = msg.get_payload()?;
    info!(user_id, "Handling ban event for user");

    let user = users::fetch_one(&ctx, user_id).await?;
    if user.privileges.is_publicly_visible() && user.privileges.can_login() {
        return Ok(());
    }

    let mut result = Ok(());
    for session in sessions::fetch_by_user_id(&ctx, user_id).await? {
        if let Err(err) = sessions::delete(&ctx, &session).await {
            error!(user_id, session_id = %session.session_id, ?err, "Failed to tear down session");
            result = Err(err);
        }
    }
    result?;

    info!(user_id, "Successfully handled ban event for user");
    Ok(())
}
