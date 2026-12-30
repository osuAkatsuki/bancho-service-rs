use crate::common::error::ServiceResult;
use crate::common::state::AppState;
use crate::usecases::clan_chat;
use redis::Msg;
use tracing::info;

/// The player joined or left a clan.
pub async fn handle(ctx: AppState, msg: Msg) -> ServiceResult<()> {
    let user_id: i64 = msg.get_payload()?;
    info!(user_id, "Handling update user clan event for user");

    clan_chat::follow_player(&ctx, user_id).await?;

    info!(
        user_id,
        "Successfully handled update user clan event for user"
    );
    Ok(())
}
