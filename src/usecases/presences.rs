use crate::common::context::Context;
use crate::common::error::{AppError, ServiceResult, unexpected};
use crate::entities::bot;
use crate::entities::gamemodes::Gamemode;
use crate::models::presences::Presence;
use crate::models::privileges::Privileges;
use crate::repositories::presences;
use crate::repositories::streams::StreamName;
use crate::usecases::streams;
use bancho_protocol::messages::server::UserLogout;
use bancho_protocol::structures::{Action, Country, Mods};

pub async fn create_default<C: Context>(
    ctx: &C,
    user_id: i64,
    username: String,
    privileges: Privileges,
    ranked_score: u64,
    total_score: u64,
    accuracy: f64,
    playcount: u32,
    performance: u32,
    global_rank: usize,
    country: Country,
    latitude: f32,
    longitude: f32,
    utc_offset: i8,
) -> ServiceResult<Presence> {
    create(
        ctx,
        user_id,
        username,
        privileges,
        Action::Idle,
        "".to_string(),
        "".to_string(),
        0,
        Default::default(),
        Gamemode::Standard,
        ranked_score,
        total_score,
        accuracy,
        playcount,
        performance,
        global_rank,
        country,
        latitude,
        longitude,
        utc_offset,
    )
    .await
}

pub async fn create<C: Context>(
    ctx: &C,
    user_id: i64,
    username: String,
    privileges: Privileges,
    action: Action,
    info_text: String,
    beatmap_md5: String,
    beatmap_id: i32,
    mods: Mods,
    mode: Gamemode,
    ranked_score: u64,
    total_score: u64,
    accuracy: f64,
    playcount: u32,
    performance: u32,
    global_rank: usize,
    country: Country,
    latitude: f32,
    longitude: f32,
    utc_offset: i8,
) -> ServiceResult<Presence> {
    match presences::create(
        ctx,
        user_id,
        username,
        privileges.to_bancho().bits() as _,
        action as _,
        info_text,
        beatmap_md5,
        beatmap_id,
        mods.bits(),
        mode as _,
        ranked_score,
        total_score,
        accuracy,
        playcount,
        performance,
        global_rank,
        country.code().to_string(),
        latitude,
        longitude,
        utc_offset,
    )
    .await
    {
        Ok(presence) => Presence::try_from(presence),
        Err(e) => unexpected(e),
    }
}

pub async fn fetch_one<C: Context>(ctx: &C, user_id: i64) -> ServiceResult<Presence> {
    match presences::fetch_one(ctx, user_id).await {
        Ok(Some(presence)) => Presence::try_from(presence),
        Ok(None) => Err(AppError::PresencesNotFound),
        Err(e) => unexpected(e),
    }
}

/// More players than a client shows at once. A request may name each of them once; others are left out.
const MAX_PRESENCES_PER_REQUEST: usize = 1024;

pub async fn fetch_multiple<C: Context>(
    ctx: &C,
    user_ids: &[i32],
) -> ServiceResult<Vec<(i32, Option<Presence>)>> {
    let user_ids = &first_unique(user_ids, MAX_PRESENCES_PER_REQUEST);
    match presences::fetch_multiple(ctx, user_ids).await {
        Ok(presences) => user_ids
            .iter()
            .zip(presences)
            .map(|(user_id, presence)| match presence {
                None => Ok((*user_id, None)),
                Some(presence) => Ok((*user_id, Some(Presence::try_from(presence)?))),
            })
            .collect(),
        Err(e) => unexpected(e),
    }
}

/// The first `max` different ids, in their order.
fn first_unique(user_ids: &[i32], max: usize) -> Vec<i32> {
    let mut seen = std::collections::HashSet::new();
    user_ids
        .iter()
        .copied()
        .filter(|user_id| seen.insert(*user_id))
        .take(max)
        .collect()
}

pub async fn fetch_user_ids<C: Context>(ctx: &C) -> ServiceResult<Vec<i32>> {
    match presences::fetch_user_ids(ctx).await {
        Ok(user_ids) => Ok(user_ids),
        Err(e) => unexpected(e),
    }
}

pub async fn fetch_all<C: Context>(ctx: &C) -> ServiceResult<Vec<Presence>> {
    match presences::fetch_all(ctx).await {
        Ok(presences) => presences.map(Presence::try_from).collect(),
        Err(e) => unexpected(e),
    }
}

/// The players whom others see online. The bot isn't a player.
pub async fn fetch_visible_player_count<C: Context>(ctx: &C) -> ServiceResult<u64> {
    let presences = fetch_all(ctx).await?;
    let is_visible_player =
        |presence: &&Presence| presence.is_publicly_visible() && presence.user_id != bot::BOT_ID;
    Ok(presences.iter().filter(is_visible_player).count() as _)
}

pub async fn update<C: Context>(ctx: &C, presence: Presence) -> ServiceResult<Presence> {
    match presences::update(ctx, presence.clone().into()).await {
        Ok(_) => Ok(presence),
        Err(e) => unexpected(e),
    }
}

pub async fn delete<C: Context>(ctx: &C, user_id: i64) -> ServiceResult<()> {
    match presences::delete(ctx, user_id).await {
        Ok(_) => Ok(()),
        Err(e) => unexpected(e),
    }
}

/// Takes the player off the list of online players unless they have a session. Returns whether it did.
pub async fn delete_if_offline<C: Context>(ctx: &C, user_id: i64) -> ServiceResult<bool> {
    let deleted = presences::delete_if_offline(ctx, user_id).await?;
    if deleted {
        let logout_notification = UserLogout::new(user_id as _);
        streams::broadcast_message(ctx, StreamName::Main, logout_notification, None, None).await?;
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_each_player_once_and_for_no_more_than_the_limit() {
        assert_eq!(first_unique(&[3, 1, 3, 2, 1], 10), vec![3, 1, 2]);
        assert_eq!(first_unique(&[7; 100_000], 10), vec![7]);
        let many: Vec<i32> = (0..5000).collect();
        assert_eq!(first_unique(&many, MAX_PRESENCES_PER_REQUEST).len(), 1024);
    }
}
