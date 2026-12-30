use crate::api::RequestContext;
use crate::common::error::AppError;
use crate::events::EventResult;
use crate::models::sessions::Session;
use crate::usecases::channels;
use bancho_protocol::messages::Message;
use bancho_protocol::messages::client::JoinChannel;
use bancho_protocol::messages::server::{ChannelJoinSuccess, ChannelKick};

pub async fn handle(ctx: &RequestContext, session: &Session, args: JoinChannel<'_>) -> EventResult {
    match args.name {
        "#highlight" | "#userlog" => Ok(None),
        channel_name => {
            let name = match channels::get_channel_name(ctx, session, channel_name).await {
                Ok(name) => name,
                // Games join the channels that were open last time, so this can be of a clan that the player left since
                Err(AppError::ClansUserNotInClan) => {
                    return Ok(Some(Message::serialize(ChannelKick { name: channel_name })));
                }
                Err(e) => return Err(e),
            };
            channels::join(ctx, session, name).await?;
            Ok(Some(Message::serialize(ChannelJoinSuccess {
                name: channel_name,
            })))
        }
    }
}
