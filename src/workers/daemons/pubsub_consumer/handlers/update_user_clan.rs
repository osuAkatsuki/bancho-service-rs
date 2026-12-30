use crate::common::error::ServiceResult;
use crate::common::state::AppState;
use crate::usecases::clan_chat;
use redis::Msg;
use tokio::sync::Mutex;
use tracing::info;

/// Events run at the same time. If a player leaves a clan and joins another, the first one mustn't finish last with the
/// clan that it read before.
static ONE_AT_A_TIME: Mutex<()> = Mutex::const_new(());

/// The player joined or left a clan.
pub async fn handle(ctx: AppState, msg: Msg) -> ServiceResult<()> {
    let user_id: i64 = msg.get_payload()?;
    info!(user_id, "Handling update user clan event for user");

    let _turn = ONE_AT_A_TIME.lock().await;
    clan_chat::move_player_to_current_clan(&ctx, user_id).await?;

    info!(
        user_id,
        "Successfully handled update user clan event for user"
    );
    Ok(())
}
