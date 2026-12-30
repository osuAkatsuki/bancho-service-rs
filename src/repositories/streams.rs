use crate::common::context::{Context, PoolContext};
use crate::common::error::{AppError, ServiceResult};
use crate::entities::channels::ChannelName;
use crate::entities::streams::{MessageInfo, StreamMessage, StreamReadMessage, StreamReadReply};
use hashbrown::HashMap;
use redis::AsyncCommands;
use redis::aio::MultiplexedConnection;
use redis::streams::{StreamRangeReply, StreamTrimOptions, StreamTrimmingMode};
use std::fmt::{Display, Formatter};
use std::str::FromStr;
use uuid::Uuid;

#[derive(Copy, Clone)]
pub enum StreamName<'a> {
    /// This stream is used to enqueue to a session
    /// Attached is the session_id
    User(Uuid),
    /// This stream is used to broadcast global events
    Main,
    /// This stream is used to broadcast multiplayer updates
    Lobby,
    /// This stream is used to broadcast to Akatsuki+ users
    Donator,
    /// This stream is used to broadcast to staff members
    Staff,
    /// This stream is used to broadcast to developers
    Dev,
    Channel(ChannelName<'a>),
    /// This stream is used to broadcast to spectators
    /// Attached is the session_id of the host
    Spectator(Uuid),
    /// This stream is used to broadcast to multiplayer matches
    Multiplayer(i64),
    /// This stream is used to broadcast to active multiplayer games
    Multiplaying(i64),
}

impl<'a> StreamName<'a> {
    pub fn from_key(stream_key: &'a str) -> ServiceResult<Self> {
        const STREAM_KEY_BASE: &str = const_str::concat!(BASE_KEY, ":");
        match stream_key.strip_prefix(STREAM_KEY_BASE) {
            None => Err(AppError::StreamsInvalidKey),
            Some(stream_name) => match stream_name {
                "main" => Ok(StreamName::Main),
                "lobby" => Ok(StreamName::Lobby),
                "donator" => Ok(StreamName::Donator),
                "staff" => Ok(StreamName::Staff),
                "dev" => Ok(StreamName::Dev),
                _ => match stream_name.strip_prefix("user:") {
                    Some(session_id_str) => Ok(StreamName::User(Uuid::parse_str(session_id_str)?)),
                    None => match stream_name.strip_prefix("channel:") {
                        Some(channel_key) => {
                            let channel_name = ChannelName::from_key(channel_key)?;
                            Ok(StreamName::Channel(channel_name))
                        }
                        None => match stream_name.strip_prefix("spectator:") {
                            Some(host_session_id_str) => {
                                let host_session_id = Uuid::parse_str(host_session_id_str)?;
                                Ok(StreamName::Spectator(host_session_id))
                            }
                            None => match stream_name.strip_prefix("multiplayer:") {
                                Some(match_id_str) => {
                                    let match_id = i64::from_str(match_id_str)?;
                                    Ok(StreamName::Multiplayer(match_id))
                                }
                                None => match stream_name.strip_prefix("multiplaying:") {
                                    Some(match_id_str) => {
                                        let match_id = i64::from_str(match_id_str)?;
                                        Ok(StreamName::Multiplaying(match_id))
                                    }
                                    None => Err(AppError::StreamsInvalidKey),
                                },
                            },
                        },
                    },
                },
            },
        }
    }
}

impl Display for StreamName<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            StreamName::User(session_id) => write!(f, "user:{}", session_id),
            StreamName::Main => write!(f, "main"),
            StreamName::Lobby => write!(f, "lobby"),
            StreamName::Donator => write!(f, "donator"),
            StreamName::Staff => write!(f, "staff"),
            StreamName::Dev => write!(f, "dev"),
            StreamName::Channel(channel_name) => write!(f, "channel:{channel_name}"),
            StreamName::Spectator(session_id) => write!(f, "spectator:{}", session_id),
            StreamName::Multiplayer(match_id) => write!(f, "multiplayer:{}", match_id),
            StreamName::Multiplaying(match_id) => write!(f, "multiplaying:{}", match_id),
        }
    }
}

const BASE_KEY: &str = "akatsuki:bancho:streams";
const ALL_KEY: &str = const_str::concat!(BASE_KEY, ":*");
pub(super) fn make_key(stream_name: StreamName) -> String {
    format!("{BASE_KEY}:{stream_name}")
}

pub(super) fn make_offsets_key<T: Display>(session_id: T) -> String {
    format!("akatsuki:bancho:sessions:{session_id}:stream_offsets")
}

pub async fn fetch_all<C: Context>(ctx: &C) -> anyhow::Result<Vec<String>> {
    let mut redis = ctx.redis().await?;
    let mut iter: redis::AsyncIter<String> = redis.scan_match(ALL_KEY).await?;
    let mut keys = vec![];
    while let Some(stream_name) = iter.next_item().await {
        keys.push(stream_name?);
    }
    Ok(keys)
}

pub async fn broadcast_data<C: Context>(
    ctx: &C,
    stream_name: StreamName<'_>,
    data: &[u8],
    info: MessageInfo,
) -> anyhow::Result<()> {
    let mut redis = ctx.redis().await?;
    let key = make_key(stream_name);
    let message = StreamMessage::new(data, info);
    let _: () = redis.xadd(key, "*", &message.items()).await?;
    Ok(())
}

pub async fn broadcast_to_sessions<C: Context>(
    ctx: &C,
    session_ids: &[Uuid],
    data: &[u8],
) -> anyhow::Result<()> {
    if session_ids.is_empty() {
        return Ok(());
    }

    let message = StreamMessage::new(
        data,
        MessageInfo {
            excluded_session_ids: None,
            read_privileges: None,
        },
    );
    let mut pipeline = redis::pipe();
    for session_id in session_ids {
        pipeline
            .xadd(
                make_key(StreamName::User(*session_id)),
                "*",
                &message.items(),
            )
            .ignore();
    }
    let mut redis = ctx.redis().await?;
    pipeline.exec_async(&mut *redis).await?;
    Ok(())
}

pub async fn read_pending_messages<C: Context>(
    ctx: &C,
    session_id: Uuid,
) -> anyhow::Result<Vec<StreamReadMessage>> {
    let mut redis = ctx.redis().await?;
    let offsets = get_offsets(&mut redis, session_id).await?;
    if offsets.is_empty() {
        return Ok(vec![]);
    }

    // What is sent to the session itself comes first, so that a chat opens before its messages arrive
    let own_stream = make_key(StreamName::User(session_id));
    let mut offsets: Vec<(String, String)> = offsets.into_iter().collect();
    offsets.sort_by_key(|(stream_name, _)| *stream_name != own_stream);
    let (streams, ids): (Vec<String>, Vec<String>) = offsets.into_iter().unzip();
    let reply: Option<StreamReadReply> = redis.xread(&streams, &ids).await?;
    match reply {
        None => Ok(vec![]),
        Some(reply) => {
            let mut read_offsets = vec![];
            let mut messages = vec![];
            for stream in reply.streams {
                if let Some(last_message) = stream.messages.last() {
                    read_offsets.push((stream.stream_name, last_message.message_id.clone()));
                }
                messages.extend(stream.messages);
            }

            advance_offsets(&mut redis, session_id, &read_offsets).await?;
            Ok(messages)
        }
    }
}

pub async fn is_joined<C: Context>(
    ctx: &C,
    session_id: Uuid,
    stream_name: StreamName<'_>,
) -> anyhow::Result<bool> {
    let mut redis = ctx.redis().await?;
    let key = make_key(stream_name);
    let offsets_key = make_offsets_key(session_id);
    Ok(redis.hexists(offsets_key, key).await?)
}

pub async fn set_offset<C: Context>(
    ctx: &C,
    session_id: Uuid,
    stream_name: StreamName<'_>,
    id: String,
) -> anyhow::Result<()> {
    let mut redis = ctx.redis().await?;
    let key = make_key(stream_name);
    let offsets_key = make_offsets_key(session_id);
    Ok(redis.hset(offsets_key, key, id).await?)
}

pub async fn remove_offset<C: Context>(
    ctx: &C,
    session_id: Uuid,
    stream_name: StreamName<'_>,
) -> anyhow::Result<()> {
    let mut redis = ctx.redis().await?;
    let key = make_key(stream_name);
    let offsets_key = make_offsets_key(session_id);
    Ok(redis.hdel(offsets_key, key).await?)
}

pub async fn remove_offsets<C: Context>(ctx: &C, session_id: Uuid) -> anyhow::Result<()> {
    let mut redis = ctx.redis().await?;
    let offsets_key = make_offsets_key(session_id);
    Ok(redis.del(offsets_key).await?)
}

pub async fn clear_stream<C: Context>(ctx: &C, stream_name: StreamName<'_>) -> anyhow::Result<()> {
    let mut redis = ctx.redis().await?;
    let key = make_key(stream_name);
    Ok(redis.del(key).await?)
}

pub async fn get_latest_message_id<C: Context>(
    ctx: &C,
    stream_name: StreamName<'_>,
) -> anyhow::Result<String> {
    let mut redis = ctx.redis().await?;
    let key = make_key(stream_name);
    let message_ids: StreamRangeReply = redis.xrevrange_count(key, "+", "-", 1).await?;
    match message_ids.ids.is_empty() {
        true => Ok("0-0".to_string()),
        false => Ok(message_ids.ids[0].id.clone()),
    }
}

pub async fn trim_messages<C: Context>(
    ctx: &C,
    stream_name: StreamName<'_>,
    min_id: &str,
) -> anyhow::Result<usize> {
    let mut redis = ctx.redis().await?;
    let key = make_key(stream_name);
    let removed_count = redis
        .xtrim_options(
            key,
            &StreamTrimOptions::minid(StreamTrimmingMode::Exact, min_id),
        )
        .await?;
    Ok(removed_count)
}

// utility
async fn get_offsets(
    redis: &mut MultiplexedConnection,
    session_id: Uuid,
) -> anyhow::Result<HashMap<String, String>> {
    let offsets_key = make_offsets_key(&session_id);
    Ok(redis.hgetall(offsets_key).await?)
}

/// Only for streams that the session is still in. Another process can take it out of one while it's reading, such as
/// when a player is kicked from a chat, and must not be undone.
async fn advance_offsets(
    redis: &mut MultiplexedConnection,
    session_id: Uuid,
    read_offsets: &[(String, String)],
) -> anyhow::Result<()> {
    const ADVANCE_EXISTING: &str = r#"
        for i = 1, #ARGV, 2 do
            if redis.call('HEXISTS', KEYS[1], ARGV[i]) == 1 then
                redis.call('HSET', KEYS[1], ARGV[i], ARGV[i + 1])
            end
        end
    "#;

    let script = redis::Script::new(ADVANCE_EXISTING);
    let mut invocation = script.key(make_offsets_key(session_id));
    for (stream_name, message_id) in read_offsets {
        invocation.arg(stream_name).arg(message_id);
    }
    let _: () = invocation.invoke_async(redis).await?;
    Ok(())
}
