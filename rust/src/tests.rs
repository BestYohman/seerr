//! Requests through the whole program, compared with what the original answers.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::state::{AppRef, AppState};
use crate::user::{User, UserType};

async fn app(settings: Value) -> AppRef {
    let db = crate::db::memory().await;
    let mut admin = User {
        id: 1,
        email: "admin@seerr.dev".into(),
        username: Some("admin".into()),
        plex_username: Some("admin".into()),
        plex_id: Some(1),
        permissions: 2,
        avatar: crate::user::gravatar("admin@seerr.dev"),
        user_type: UserType::Plex as i64,
        password: Some("$2b$12$Z5V2P5HZgmx4/AnWFMZN1.aD5AM1NucNi.mhNTSQ9oVtmdzu7Le/a".into()),
        ..Default::default()
    };
    admin.save(&db).await.unwrap();
    Arc::new(AppState {
        settings: crate::settings::Settings::in_memory(settings),
        db,
        http: reqwest::Client::new(),
        config: std::env::temp_dir(),
        restart_required: AtomicBool::new(false),
    })
}

async fn call(app: &AppRef, request: Request<Body>) -> (StatusCode, Vec<(String, String)>, String) {
    let response = crate::router(app.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

fn get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

fn post_json(path: &str, body: Value) -> Request<Body> {
    Request::post(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn cookie_of(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .find(|(k, _)| k == "set-cookie")
        .map(|(_, v)| v.split(';').next().unwrap().to_string())
        .expect("a cookie")
}

#[tokio::test]
async fn api_sign_in_and_out_like_seerr() {
    let app = app(json!({"public": {"initialized": true}})).await;

    let (status, _, body) = call(&app, get("/api/v1/auth/me")).await;
    assert_eq!(status, 401);
    assert_eq!(
        body,
        r#"{"message":"cookie 'connect.sid' required","errors":[{"path":"/api/v1/auth/me","message":"cookie 'connect.sid' required"}]}"#
    );

    let (status, _, body) = call(
        &app,
        post_json(
            "/api/v1/auth/local",
            json!({"email": "admin@seerr.dev", "password": "nope"}),
        ),
    )
    .await;
    assert_eq!(
        (status.as_u16(), body.as_str()),
        (403, r#"{"message":"Access denied."}"#)
    );

    let (status, _, body) = call(&app, post_json("/api/v1/auth/local", json!({}))).await;
    assert_eq!(status, 400);
    assert!(body.starts_with(r#"{"message":"request/body must have required property 'email'""#));

    let (status, headers, body) = call(
        &app,
        post_json(
            "/api/v1/auth/local",
            json!({"email": "ADMIN@seerr.dev", "password": "test1234"}),
        ),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        body,
        r#"{"permissions":0,"warnings":[],"id":1,"requestCount":0,"displayName":"admin@seerr.dev"}"#
    );
    let cookie = cookie_of(&headers);
    assert!(cookie.starts_with("connect.sid=s%3A"));

    let request = Request::get("/api/v1/auth/me")
        .header("cookie", &cookie)
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = call(&app, request).await;
    assert_eq!(status, 200);
    let me: Value = serde_json::from_str(&body).unwrap();
    let keys: Vec<&str> = me.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "permissions",
            "warnings",
            "id",
            "email",
            "plexUsername",
            "jellyfinUsername",
            "username",
            "recoveryLinkExpirationDate",
            "userType",
            "plexId",
            "jellyfinUserId",
            "avatar",
            "avatarETag",
            "avatarVersion",
            "movieQuotaLimit",
            "movieQuotaDays",
            "tvQuotaLimit",
            "tvQuotaDays",
            "createdAt",
            "updatedAt",
            "requestCount",
            "displayName",
            "settings"
        ]
    );
    assert_eq!(me["displayName"], "admin");
    assert_eq!(
        me["avatar"],
        "https://gravatar.com/avatar/abe004981d8c301dd39ae36ee1d5d18d?default=mm&size=200"
    );

    let request = Request::post("/api/v1/auth/logout")
        .header("cookie", &cookie)
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = call(&app, request).await;
    assert_eq!(
        (status.as_u16(), body.as_str()),
        (200, r#"{"status":"ok"}"#)
    );

    let request = Request::get("/api/v1/auth/me")
        .header("cookie", &cookie)
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = call(&app, request).await;
    assert_eq!(status, 403);
    assert_eq!(
        body,
        r#"{"status":403,"error":"You do not have permission to access this endpoint"}"#
    );
}

#[tokio::test]
async fn api_key_acts_as_the_admin() {
    let app = app(json!({"main": {"apiKey": "secret-key"}})).await;
    let request = Request::get("/api/v1/auth/me")
        .header("x-api-key", "secret-key")
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = call(&app, request).await;
    assert_eq!(status, 200);
    assert!(body.contains(r#""id":1"#));
    let request = Request::get("/api/v1/auth/me")
        .header("x-api-key", "wrong")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&app, request).await.0, 403);
}

#[tokio::test]
async fn public_settings_have_seerrs_names() {
    let app = app(json!({})).await;
    let (status, _, body) = call(&app, get("/api/v1/settings/public")).await;
    assert_eq!(status, 200);
    let public: Value = serde_json::from_str(&body).unwrap();
    let keys: Vec<&str> = public
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "initialized",
            "applicationTitle",
            "applicationUrl",
            "hideAvailable",
            "hideBlocklisted",
            "hideRequested",
            "localLogin",
            "mediaServerLogin",
            "jellyfinExternalHost",
            "jellyfinForgotPasswordUrl",
            "movie4kEnabled",
            "series4kEnabled",
            "discoverRegion",
            "streamingRegion",
            "originalLanguage",
            "mediaServerType",
            "partialRequestsEnabled",
            "enableSpecialEpisodes",
            "cacheImages",
            "booksEnabled",
            "vapidPublic",
            "enablePushRegistration",
            "locale",
            "emailEnabled",
            "userEmailRequired",
            "newPlexLogin",
            "youtubeUrl",
            "versionCheck",
            "plexClientIdentifier"
        ]
    );
    let (_, _, body) = call(&app, get("/api/v1/status?checkUpdateAvailable=false")).await;
    assert_eq!(
        body,
        r#"{"version":"develop-local","commitTag":"local","restartRequired":false}"#
    );
    let (_, _, body) = call(&app, get("/api/v1")).await;
    assert_eq!(body, r#"{"api":"Seerr API","version":"1.0"}"#);
    let (status, _, body) = call(&app, get("/api/v1/")).await;
    assert_eq!(status, 404);
    assert_eq!(
        body,
        r#"{"message":"not found","errors":[{"path":"/api/v1/","message":"not found"}]}"#
    );
}

#[tokio::test]
async fn pages_send_people_to_setup_then_sign_in() {
    let app = app(json!({})).await;
    let (status, headers, _) = call(&app, get("/")).await;
    assert_eq!(status, 307);
    assert!(
        headers
            .iter()
            .any(|(k, v)| k == "location" && v == "/setup")
    );

    let app = crate::tests::app(json!({"public": {"initialized": true}})).await;
    let (status, headers, _) = call(&app, get("/requests?filter=all")).await;
    assert_eq!(status, 307);
    assert!(
        headers
            .iter()
            .any(|(k, v)| k == "location" && v == "/login?next=%2Frequests%3Ffilter%3Dall")
    );

    let (status, _, body) = call(&app, get("/login")).await;
    assert_eq!(status, 200);
    assert!(body.contains(r#"<html lang="en" dir="ltr""#));
    assert!(body.contains(r#"action="/login/local""#));
    assert!(body.contains("Sign In - Seerr</title>"));

    // Wrong password: the form again, with the message announced
    let request = Request::post("/login/local")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(
            "email=admin%40seerr.dev&password=nope&next=%2Frequests",
        ))
        .unwrap();
    let (status, _, body) = call(&app, request).await;
    assert_eq!(status, 200);
    assert!(body.contains(r#"role="alert""#));
    assert!(body.contains("The username or password is incorrect."));
    assert!(body.contains(r#"value="admin@seerr.dev""#));

    let request = Request::post("/login/local")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(
            "email=admin%40seerr.dev&password=test1234&next=%2Frequests",
        ))
        .unwrap();
    let (status, headers, _) = call(&app, request).await;
    assert_eq!(status, 303);
    assert!(
        headers
            .iter()
            .any(|(k, v)| k == "location" && v == "/requests")
    );
    let cookie = cookie_of(&headers);

    let request = Request::get("/")
        .header("cookie", &cookie)
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = call(&app, request).await;
    assert_eq!(status, 200);
    assert!(body.contains("Skip to Content"));
    assert!(body.contains(r#"aria-current="page""#));
    assert!(body.contains("Your Account, admin"));

    // Another site cannot send the form
    let request = Request::post("/logout")
        .header("cookie", &cookie)
        .header("origin", "https://evil.example")
        .header("host", "localhost:5055")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&app, request).await.0, 403);
}

#[tokio::test]
async fn pages_come_in_the_chosen_language() {
    let app = app(json!({"public": {"initialized": true}})).await;
    let request = Request::get("/login")
        .header("cookie", "locale=de")
        .body(Body::empty())
        .unwrap();
    let (_, _, body) = call(&app, request).await;
    assert!(body.contains(r#"<html lang="de""#));
    assert!(body.contains("Anmelden"));
    let request = Request::get("/login")
        .header("cookie", "locale=ar")
        .body(Body::empty())
        .unwrap();
    let (_, _, body) = call(&app, request).await;
    assert!(body.contains(r#"dir="rtl""#));
}
