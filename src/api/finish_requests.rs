use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::panic::resume_unwind;
use std::time::Duration;
use tokio::time::timeout;
use tracing::error;

/// Longer than Cloudflare waits for an answer (100 seconds). It only stops requests that are stuck.
const TIME_LIMIT: Duration = Duration::from_secs(120);

/// Handles a request to the end, even if the client hangs up. Without it, axum drops the handler at the `.await`
/// it has reached: a player who quits could lose their session but stay in the list of online players.
pub async fn finish_requests(request: Request, next: Next) -> Response {
    match tokio::spawn(timeout(TIME_LIMIT, next.run(request))).await {
        Ok(Ok(response)) => response,
        Ok(Err(_)) => {
            error!("Stopped a request that took longer than {TIME_LIMIT:?}");
            StatusCode::GATEWAY_TIMEOUT.into_response()
        }
        // Nothing aborts the task, so it can only have panicked.
        Err(e) => resume_unwind(e.into_panic()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::middleware::from_fn;
    use axum::routing::post;
    use std::sync::Arc;
    use tokio::io::AsyncWriteExt;
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::Notify;

    #[tokio::test]
    async fn a_request_is_finished_after_the_client_hangs_up() {
        let started = Arc::new(Notify::new());
        let hung_up = Arc::new(Notify::new());
        let finished = Arc::new(Notify::new());
        let handler = {
            let (started, hung_up, finished) = (started.clone(), hung_up.clone(), finished.clone());
            move || async move {
                started.notify_one();
                hung_up.notified().await;
                finished.notify_one();
            }
        };
        let app = Router::new()
            .route("/", post(handler))
            .layer(from_fn(finish_requests));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });

        let mut client = TcpStream::connect(address).await.unwrap();
        client
            .write_all(b"POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n")
            .await
            .unwrap();
        started.notified().await;
        drop(client);
        // Long enough for the server to notice
        tokio::time::sleep(Duration::from_millis(100)).await;
        hung_up.notify_one();

        timeout(Duration::from_secs(5), finished.notified())
            .await
            .expect("the request should be finished");
    }
}
