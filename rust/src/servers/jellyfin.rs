//! Jellyfin and Emby, which share one API. This part signs people in; the library
//! scan adds to it.

use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::settings::MediaServerType;
use crate::state::version;

#[derive(Debug, thiserror::Error)]
pub enum JellyfinError {
    #[error("InvalidUrl")]
    InvalidUrl,
    #[error("InvalidCredentials")]
    InvalidCredentials,
    #[error("ConnectionError")]
    ConnectionError,
    #[error("InvalidAuthToken")]
    InvalidAuthToken,
    #[error("Unknown")]
    Unknown(u16),
}

impl JellyfinError {
    pub fn status(&self) -> u16 {
        match self {
            Self::InvalidUrl => 404,
            Self::InvalidCredentials => 401,
            Self::ConnectionError => 502,
            Self::InvalidAuthToken => 500,
            Self::Unknown(s) => *s,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct LoginResponse {
    pub user: JellyfinUser,
    pub access_token: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct JellyfinUser {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub server_id: String,
    #[serde(default)]
    pub policy: Policy,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Policy {
    #[serde(default)]
    pub is_administrator: bool,
}

pub struct Jellyfin {
    http: reqwest::Client,
    host: String,
    authorization: String,
}

impl Jellyfin {
    pub fn new(
        http: &reqwest::Client,
        host: &str,
        token: Option<&str>,
        device_id: Option<&str>,
        server_type: MediaServerType,
    ) -> Self {
        use base64::Engine;
        let device = device_id
            .filter(|d| !d.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| base64::engine::general_purpose::STANDARD.encode("BOT_seerr"));
        let app_version = if server_type == MediaServerType::Emby {
            "1.0.0".to_string()
        } else {
            version()
        };
        let mut authorization = format!(
            r#"MediaBrowser Client="Seerr", Device="Seerr", DeviceId="{device}", Version="{app_version}""#
        );
        if let Some(token) = token.filter(|t| !t.is_empty()) {
            authorization.push_str(&format!(r#", Token="{token}""#));
        }
        Jellyfin {
            http: http.clone(),
            host: host.trim_end_matches('/').to_string(),
            authorization,
        }
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.host))
            .header(AUTHORIZATION, &self.authorization)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json")
    }

    /// Signs in. The first try passes on the person's address, as Seerr does.
    pub async fn login(
        &self,
        username: &str,
        password: &str,
        client_ip: Option<&str>,
    ) -> Result<LoginResponse, JellyfinError> {
        let body = json!({ "Username": username, "Pw": password });
        let attempt = |forward: bool| {
            let mut r = self
                .request(reqwest::Method::POST, "/Users/AuthenticateByName")
                .json(&body);
            if let (true, Some(ip)) = (forward, client_ip) {
                r = r.header("X-Forwarded-For", ip);
            }
            r.send()
        };

        match attempt(true).await {
            Err(_) => return Err(JellyfinError::InvalidUrl),
            Ok(r) if r.status().as_u16() == 401 => return Err(JellyfinError::InvalidCredentials),
            Ok(r) if r.status().is_success() => {
                if let Ok(login) = r.json::<LoginResponse>().await {
                    return Ok(login);
                }
            }
            Ok(_) => {}
        }
        match attempt(false).await {
            Err(_) => Err(JellyfinError::ConnectionError),
            Ok(r) if r.status().as_u16() == 401 => Err(JellyfinError::InvalidCredentials),
            Ok(r) if r.status().is_success() => {
                r.json().await.map_err(|_| JellyfinError::Unknown(500))
            }
            Ok(r) => Err(JellyfinError::Unknown(r.status().as_u16())),
        }
    }

    pub async fn server_name(&self) -> Result<String, JellyfinError> {
        let r = self
            .request(reqwest::Method::GET, "/System/Info/Public")
            .send()
            .await
            .map_err(|_| JellyfinError::ConnectionError)?;
        if !r.status().is_success() {
            return Err(JellyfinError::Unknown(r.status().as_u16()));
        }
        let info: Value = r.json().await.map_err(|_| JellyfinError::Unknown(500))?;
        Ok(info["ServerName"].as_str().unwrap_or_default().to_string())
    }

    /// Makes an API key for Seerr with the signed-in admin's token
    pub async fn create_api_token(&self, app_name: &str) -> Result<String, JellyfinError> {
        let created = self
            .request(reqwest::Method::POST, &format!("/Auth/Keys?App={app_name}"))
            .send()
            .await
            .map_err(|_| JellyfinError::ConnectionError)?;
        if !created.status().is_success() {
            return Err(JellyfinError::InvalidAuthToken);
        }
        let keys: Value = self
            .request(reqwest::Method::GET, "/Auth/Keys")
            .send()
            .await
            .map_err(|_| JellyfinError::ConnectionError)?
            .json()
            .await
            .map_err(|_| JellyfinError::InvalidAuthToken)?;
        keys["Items"]
            .as_array()
            .and_then(|items| {
                items
                    .iter()
                    .rev()
                    .find(|i| i["AppName"] == app_name)
                    .and_then(|i| i["AccessToken"].as_str())
            })
            .map(str::to_string)
            .ok_or(JellyfinError::InvalidAuthToken)
    }

    /// Forgets the device a person signed in with, when they sign out
    pub async fn delete_device(&self, device_id: &str) -> Result<(), JellyfinError> {
        let r = self
            .request(reqwest::Method::DELETE, "/Devices")
            .query(&[("Id", device_id)])
            .send()
            .await
            .map_err(|_| JellyfinError::ConnectionError)?;
        if r.status().is_success() {
            Ok(())
        } else {
            Err(JellyfinError::Unknown(r.status().as_u16()))
        }
    }

    pub async fn quick_connect_initiate(&self) -> Result<Value, JellyfinError> {
        let r = self
            .request(reqwest::Method::POST, "/QuickConnect/Initiate")
            .send()
            .await
            .map_err(|_| JellyfinError::ConnectionError)?;
        if !r.status().is_success() {
            return Err(JellyfinError::Unknown(r.status().as_u16()));
        }
        r.json().await.map_err(|_| JellyfinError::Unknown(500))
    }

    pub async fn quick_connect_check(&self, secret: &str) -> Result<Value, JellyfinError> {
        let r = self
            .request(reqwest::Method::GET, "/QuickConnect/Connect")
            .query(&[("Secret", secret)])
            .send()
            .await
            .map_err(|_| JellyfinError::ConnectionError)?;
        if !r.status().is_success() {
            return Err(JellyfinError::Unknown(r.status().as_u16()));
        }
        r.json().await.map_err(|_| JellyfinError::Unknown(500))
    }

    pub async fn quick_connect_authenticate(
        &self,
        secret: &str,
    ) -> Result<LoginResponse, JellyfinError> {
        let r = self
            .request(reqwest::Method::POST, "/Users/AuthenticateWithQuickConnect")
            .json(&json!({ "Secret": secret }))
            .send()
            .await
            .map_err(|_| JellyfinError::ConnectionError)?;
        match r.status().as_u16() {
            200..=299 => r.json().await.map_err(|_| JellyfinError::Unknown(500)),
            401 => Err(JellyfinError::InvalidCredentials),
            s => Err(JellyfinError::Unknown(s)),
        }
    }
}
