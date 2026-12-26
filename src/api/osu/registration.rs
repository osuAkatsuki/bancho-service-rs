use axum::Json;
use axum::http::StatusCode;
use serde_json::{Value, json};

const MESSAGE: &str = "Please sign up on our website: akatsuki.gg/register";

/// Answers the game's own sign-up form, which shows the message next to the password.
/// It never creates an account, as the game can't show the captcha that signing up takes.
pub async fn refuse() -> (StatusCode, Json<Value>) {
    let errors = json!({ "form_error": { "user": { "password": [MESSAGE] } } });
    (StatusCode::BAD_REQUEST, Json(errors))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::routing::post;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn the_form_shows_where_to_sign_up() {
        let app = Router::new().route("/users", post(refuse));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });

        let form =
            "user[username]=Aika&user[user_email]=aika@example.com&user[password]=12345678&check=0";
        let response = reqwest::Client::new()
            .post(format!("http://{address}/users"))
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form)
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), 400);
        let errors: Value = response.json().await.unwrap();
        let shown = errors["form_error"]["user"]["password"][0]
            .as_str()
            .unwrap();
        assert!(shown.contains("akatsuki.gg/register"));
    }
}
