use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::db::Db;
use crate::settings::Settings;

pub struct AppState {
    pub settings: Arc<Settings>,
    pub db: Db,
    pub http: reqwest::Client,
    pub config: PathBuf,
    /// Set when a change only takes effect after a restart
    pub restart_required: AtomicBool,
}

pub type AppRef = Arc<AppState>;

/// The version shown on the About page and sent by /status
pub fn version() -> String {
    format!("develop-{}", commit_tag())
}

pub fn commit_tag() -> &'static str {
    option_env!("COMMIT_TAG").unwrap_or("local")
}

pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(format!("Seerr/{}", version()))
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .expect("the HTTP client starts")
}
