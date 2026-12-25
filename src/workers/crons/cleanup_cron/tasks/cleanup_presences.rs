use crate::common::context::Context;
use crate::common::error::ServiceResult;
use crate::usecases::presences;
use tracing::{error, info};

/// Takes players who have no session off the list of online players.
pub async fn cleanup_presences<C: Context>(ctx: &C) -> ServiceResult<()> {
    for user_id in presences::fetch_user_ids(ctx).await? {
        match presences::delete_if_offline(ctx, user_id as _).await {
            Ok(true) => info!(user_id, "Deleted the presence of an offline player."),
            Ok(false) => {}
            Err(e) => error!(user_id, "Failed to clean up presence: {e:?}"),
        }
    }
    Ok(())
}
