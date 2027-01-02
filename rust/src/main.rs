#![allow(dead_code)] // Some parts are for pages still being moved over; removed when all are here
//! Seerr with audiobooks, in Rust. One program: the server, the pages and, on
//! Windows, the service.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::Result;
use axum::Router;
use axum::middleware::from_fn_with_state;
use axum::routing::get;
use tower_http::compression::CompressionLayer;

mod api;
mod assets;
mod auth;
mod availability;
mod avatarproxy;
mod books;
mod cache;
mod db;
mod docs;
mod downloads;
mod entity;
mod error;
mod gate;
mod http;
mod i18n;
mod icons;
mod imageproxy;
mod issues;
mod jobs;
mod logging;
mod media_links;
mod metadata;
mod models;
mod network;
mod notify;
mod overseerr_merge;
mod pages;
mod permissions;
mod requests;
mod scanners;
mod servers;
mod service;
mod session;
mod settings;
mod settings_migrations;
mod signin;
mod state;
mod tmdb;
mod ui;
mod update;
mod user;

use state::{AppRef, AppState};

/// Where settings, the database, logs and caches are kept
fn config_directory() -> PathBuf {
    match std::env::var_os("CONFIG_DIRECTORY") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from("config"),
    }
}

pub fn router(app: AppRef) -> Router {
    // Body reading, CSRF and the API check run first, before routing, so the
    // address they settle on is the one that gets routed
    Router::new()
        .fallback_service(routes(app.clone()))
        .layer(from_fn_with_state(app, gate::gate))
}

fn routes(app: AppRef) -> Router {
    Router::new()
        .nest("/api/v1", api::router())
        .route("/api/v1/", get(api::root))
        .merge(pages::router())
        .route("/assets/{*name}", get(assets::asset))
        .route("/avatarproxy/{id}", get(avatarproxy::avatar))
        .route("/imageproxy/{kind}/{*path}", get(imageproxy::route))
        .route("/api-docs", axum::routing::any(docs::serve))
        .route("/api-docs/", axum::routing::any(docs::serve))
        .route("/api-docs/{*rest}", axum::routing::any(docs::serve))
        .fallback(assets::public_or_not_found)
        .layer(from_fn_with_state(app.clone(), auth::resolve))
        .layer(CompressionLayer::new())
        .with_state(app)
}

/// Starts everything and serves until `stop` finishes
pub async fn serve(stop: impl std::future::Future<Output = ()> + Send + 'static) -> Result<()> {
    let config = config_directory();
    std::fs::create_dir_all(&config)?;
    let _logs = logging::init(&config);
    tracing::info!("Starting Seerr version {}", state::version());

    // Run Overseerr to Seerr migration
    overseerr_merge::check(&config).await?;
    let db = db::open(&config).await?;
    let http = state::http_client();
    let settings = settings::Settings::load(&config, &db, &http).await?;
    // Settings > Network takes effect now, as in Seerr: proxy, IPv4 first, DNS cache
    let http = network::client(&settings);
    i18n::init();
    let _ = state::STARTUP_NETWORK.set(state::StartupNetwork {
        trust_proxy: settings.bool("/network/trustProxy"),
        csrf_protection: settings.bool("/network/csrfProtection"),
    });
    let app: AppRef = Arc::new(AppState {
        settings,
        db,
        http,
        config,
        restart_required: AtomicBool::new(false),
    });
    {
        let app = app.clone();
        tokio::spawn(async move { network::check_proxy(&app.settings, &app.http).await });
    }
    tracing::info!(label = "Notifications", "Registered notification agents");
    if user::User::count(&app.db).await.unwrap_or(0) > 0 {
        jobs::start(&app);
    } else {
        tracing::info!(
            label = "Server",
            "Skipping starting the scheduled jobs as we have no Plex/Jellyfin/Emby servers setup yet"
        );
    }

    // Bootstrap Discovery Sliders
    entity::discover_slider::DiscoverSlider::bootstrap(&app.db).await?;

    // Asks GitHub for updates in the background, once an hour
    {
        let app = app.clone();
        tokio::spawn(async move {
            loop {
                if app.settings.bool("/main/versionCheck") {
                    update::check(&app).await;
                }
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
            }
        });
    }

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(5055);
    let host = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".into());
    let _ = pages::APP_ROUTER.set(router(app.clone()));
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    tracing::info!(label = "Server", "Server ready on port {port}");
    axum::serve(
        listener,
        router(app).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(stop)
    .await?;
    Ok(())
}

fn main() -> Result<()> {
    if service::handles_arguments()? {
        return Ok(());
    }
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(serve(async {
            let _ = tokio::signal::ctrl_c().await;
        }))
}

#[cfg(test)]
mod tests;
