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

/// Seerr's "production" mode (NODE_ENV=production), which installed copies
/// always run in: cookies are then marked Secure
pub fn production() -> bool {
    std::env::var("NODE_ENV")
        .map(|v| v == "production")
        .unwrap_or(true)
}

/// Network settings Seerr only reads when it starts (changing them needs a restart)
pub struct StartupNetwork {
    pub trust_proxy: bool,
    pub csrf_protection: bool,
}

pub static STARTUP_NETWORK: std::sync::OnceLock<StartupNetwork> = std::sync::OnceLock::new();

/// "Trust proxy" as it was when Seerr started
pub fn trust_proxy(app: &AppState) -> bool {
    STARTUP_NETWORK
        .get()
        .map(|n| n.trust_proxy)
        .unwrap_or_else(|| app.settings.bool("/network/trustProxy"))
}

/// "CSRF protection" as it was when Seerr started
pub fn csrf_protection(app: &AppState) -> bool {
    STARTUP_NETWORK
        .get()
        .map(|n| n.csrf_protection)
        .unwrap_or_else(|| app.settings.bool("/network/csrfProtection"))
}
