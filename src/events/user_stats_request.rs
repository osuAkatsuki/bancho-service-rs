use crate::api::RequestContext;
use crate::events::EventResult;
use crate::models::sessions::Session;
use crate::usecases::presences;
use bancho_protocol::messages::Message;
use bancho_protocol::messages::client::UserStatsRequest;
use bancho_protocol::messages::server::UserLogout;

pub async fn handle(
    ctx: &RequestContext,
    session: &Session,
    args: UserStatsRequest,
) -> EventResult {
    let presences = presences::fetch_multiple(ctx, &args.user_ids.0).await?;
    let response = presences
        .into_iter()
        .flat_map(|(user_id, p)| match p {
            // The game asks for the player's own stats too, but getting them resets its filter by mode.
            _ if i64::from(user_id) == session.user_id => vec![],
            None => Message::serialize(UserLogout::new(user_id)),
            Some(presence) if !presence.is_publicly_visible() => {
                Message::serialize(UserLogout::new(user_id))
            }
            Some(presence) if presence.stats.global_rank == 0 => vec![],
            Some(presence) => Message::serialize(presence.to_bancho_stats()),
        })
        .collect();
    Ok(Some(response))
}
