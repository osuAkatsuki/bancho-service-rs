use crate::common::context::{Context, PoolContext};
use crate::entities::channels::{Channel, ChannelName};
use crate::repositories::streams;
use redis::AsyncCommands;
use std::ops::DerefMut;
use uuid::Uuid;

const TABLE_NAME: &str = "bancho_channels";
const READ_FIELDS: &str = "id, name, description, public_read, public_write, status";

pub async fn fetch_one<C: Context>(ctx: &C, channel_name: &str) -> sqlx::Result<Channel> {
    const QUERY: &str = const_str::concat!(
        "SELECT ",
        READ_FIELDS,
        " FROM ",
        TABLE_NAME,
        " WHERE name = ?"
    );
    sqlx::query_as(QUERY)
        .bind(channel_name)
        .fetch_one(ctx.db())
        .await
}

pub async fn fetch_all<C: Context>(ctx: &C) -> sqlx::Result<Vec<Channel>> {
    const QUERY: &str = const_str::concat!("SELECT ", READ_FIELDS, " FROM ", TABLE_NAME);
    sqlx::query_as(QUERY).fetch_all(ctx.db()).await
}

fn make_channel_members_key(channel_name: &ChannelName) -> String {
    format!("akatsuki:bancho:channels:{channel_name}:members")
}

fn make_session_channels_key(session_id: Uuid) -> String {
    format!("akatsuki:bancho:session:{session_id}:channels")
}

pub async fn fetch_session_channels<C: Context>(
    ctx: &C,
    session_id: Uuid,
) -> anyhow::Result<Vec<String>> {
    let mut redis = ctx.redis().await?;
    let session_channels_key = make_session_channels_key(session_id);
    Ok(redis.smembers(session_channels_key).await?)
}

pub async fn fetch_channel_members<C: Context>(
    ctx: &C,
    channel_name: ChannelName<'_>,
) -> anyhow::Result<Vec<Uuid>> {
    let mut redis = ctx.redis().await?;
    let members_key = make_channel_members_key(&channel_name);
    let members: Vec<String> = redis.smembers(members_key).await?;
    Ok(members
        .iter()
        .filter_map(|m| Uuid::parse_str(m).ok())
        .collect())
}

pub async fn member_count<C: Context>(
    ctx: &C,
    channel_name: ChannelName<'_>,
) -> anyhow::Result<usize> {
    let mut redis = ctx.redis().await?;
    let members_key = make_channel_members_key(&channel_name);
    Ok(redis.scard(members_key).await?)
}

/// Joins the channel and its messages, from the given one on, at once. If a request to leave ran in between, the session
/// could go on to read a channel that it isn't a member of.
pub async fn join<C: Context>(
    ctx: &C,
    session_id: Uuid,
    channel_name: ChannelName<'_>,
    latest_message_id: String,
) -> anyhow::Result<usize> {
    let mut redis = ctx.redis().await?;
    let session_channels_key = make_session_channels_key(session_id);
    let members_key = make_channel_members_key(&channel_name);
    let member_count: [usize; 1] = redis::pipe()
        .atomic()
        .hset(
            streams::make_offsets_key(session_id),
            streams::make_key(channel_name.get_message_stream()),
            latest_message_id,
        )
        .ignore()
        .sadd(session_channels_key, channel_name.to_string())
        .ignore()
        .sadd(&members_key, session_id.to_string())
        .ignore()
        .scard(members_key)
        .query_async(redis.deref_mut())
        .await?;
    Ok(member_count[0])
}

/// Leaves the channel and its messages at once.
pub async fn leave<C: Context>(
    ctx: &C,
    session_id: Uuid,
    channel_name: ChannelName<'_>,
) -> anyhow::Result<usize> {
    let mut redis = ctx.redis().await?;
    let session_channels_key = make_session_channels_key(session_id);
    let members_key = make_channel_members_key(&channel_name);
    let member_count: [usize; 1] = redis::pipe()
        .atomic()
        .hdel(
            streams::make_offsets_key(session_id),
            streams::make_key(channel_name.get_message_stream()),
        )
        .ignore()
        .srem(session_channels_key, channel_name.to_string())
        .ignore()
        .srem(&members_key, session_id.to_string())
        .ignore()
        .scard(members_key)
        .query_async(redis.deref_mut())
        .await?;
    Ok(member_count[0])
}

pub async fn clear_session_channels<C: Context>(ctx: &C, session_id: Uuid) -> anyhow::Result<()> {
    let mut redis = ctx.redis().await?;
    let session_channels_key = make_session_channels_key(session_id);
    let _: () = redis.del(session_channels_key).await?;
    Ok(())
}
