mod finish_requests;
mod health;
pub mod osu;
pub mod v1;

use crate::api::finish_requests::finish_requests;
use crate::common::axum_ip::IpAddrInfo;
use crate::common::context::Context;
use crate::common::redis_pool::RedisPool;
use crate::common::state::AppState;
use crate::lifecycle;
use crate::models::bancho::BanchoResponse;
use crate::settings::AppSettings;
use axum::Router;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::middleware::from_fn;
use axum::routing::{get, post};
use sqlx::{MySql, Pool};
use std::net::SocketAddr;
use tokio::net::TcpListener;
use tracing::info;

pub async fn serve(settings: &AppSettings) -> anyhow::Result<()> {
    let state = lifecycle::initialize_state(&settings).await?;
    let addr = SocketAddr::from((settings.app_host, settings.app_port));
    info!("Listening on {addr}");
    let listener = TcpListener::bind(addr).await?;
    let app = Router::new()
        .merge(router())
        .route("/_health", get(health::health_check))
        .layer(from_fn(finish_requests))
        .with_state(state);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

#[derive(Clone)]
pub struct RequestContext {
    pub db: Pool<MySql>,
    pub redis: RedisPool,
    pub request_ip: IpAddrInfo,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", post(osu::bancho::controller).get(osu::bancho::index))
        .route("/users", post(osu::registration::refuse))
        .nest("/api/v1", v1::router())
}

impl FromRequestParts<AppState> for RequestContext {
    type Rejection = BanchoResponse;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let ip_info = IpAddrInfo::from_request_parts(parts, state).await?;
        Ok(Self {
            db: state.db.clone(),
            redis: state.redis.clone(),
            request_ip: ip_info,
        })
    }
}

impl Context for RequestContext {
    fn db_pool(&self) -> &Pool<MySql> {
        &self.db
    }

    fn redis_pool(&self) -> &RedisPool {
        &self.redis
    }
}
