//! plex.tv: signing in with a Plex account, and who may use the Plex server.

use serde::Deserialize;
use serde_json::Value;

const PLEX_TV: &str = "https://plex.tv";

#[derive(Debug, Clone, Deserialize)]
pub struct PlexAccount {
    pub id: i64,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub thumb: String,
    #[serde(rename = "authToken", default)]
    pub auth_token: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Pin {
    pub id: i64,
    pub code: String,
    #[serde(rename = "authToken")]
    pub auth_token: Option<String>,
}

pub struct PlexTv {
    http: reqwest::Client,
    token: String,
}

/// The headers Seerr's sign-in window sends to plex.tv
fn oauth_headers(client_id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("Accept", "application/json".into()),
        ("X-Plex-Product", "Seerr".into()),
        ("X-Plex-Version", "Plex OAuth".into()),
        ("X-Plex-Client-Identifier", client_id.into()),
        ("X-Plex-Model", "Plex OAuth".into()),
        ("X-Plex-Device-Name", "Seerr".into()),
        ("X-Plex-Language", "en".into()),
    ]
}

/// Asks plex.tv for a code to sign in with
pub async fn create_pin(http: &reqwest::Client, client_id: &str) -> anyhow::Result<Pin> {
    let mut request = http.post(format!("{PLEX_TV}/api/v2/pins?strong=true"));
    for (k, v) in oauth_headers(client_id) {
        request = request.header(k, v);
    }
    Ok(request.send().await?.error_for_status()?.json().await?)
}

/// The token, once the person has signed in on plex.tv
pub async fn check_pin(
    http: &reqwest::Client,
    client_id: &str,
    id: i64,
) -> anyhow::Result<Option<String>> {
    let mut request = http.get(format!("{PLEX_TV}/api/v2/pins/{id}"));
    for (k, v) in oauth_headers(client_id) {
        request = request.header(k, v);
    }
    let pin: Pin = request.send().await?.error_for_status()?.json().await?;
    Ok(pin.auth_token.filter(|t| !t.is_empty()))
}

/// Where to send the person to sign in, with the way back here
pub fn auth_url(client_id: &str, code: &str, forward_url: &str) -> String {
    let params = [
        ("clientID", client_id),
        ("context[device][product]", "Seerr"),
        ("context[device][version]", "Plex OAuth"),
        ("context[device][platform]", "Web"),
        ("context[device][deviceName]", "Seerr"),
        ("context[device][model]", "Plex OAuth"),
        ("context[device][layout]", "desktop"),
        ("code", code),
        ("forwardUrl", forward_url),
    ];
    let query: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
        .collect();
    format!("https://app.plex.tv/auth/#!?{}", query.join("&"))
}

impl PlexTv {
    pub fn new(http: &reqwest::Client, token: &str) -> Self {
        PlexTv {
            http: http.clone(),
            token: token.to_string(),
        }
    }

    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.http
            .get(format!("{PLEX_TV}{path}"))
            .header("X-Plex-Token", &self.token)
            .header("Accept", "application/json")
    }

    pub async fn user(&self) -> anyhow::Result<PlexAccount> {
        let response: Value = self
            .get("/users/account.json")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(serde_json::from_value(response["user"].clone())?)
    }

    /// Whether a Plex user is shared the server Seerr uses (plex.machineId)
    pub async fn check_user_access(&self, user_id: i64, machine_id: &str) -> bool {
        if machine_id.is_empty() {
            return false;
        }
        let Ok(response) = self.get("/api/users").send().await else {
            return false;
        };
        let Ok(xml) = response.text().await else {
            return false;
        };
        let Ok(doc) = roxmltree::Document::parse(&xml) else {
            return false;
        };
        doc.descendants()
            .filter(|n| n.has_tag_name("User"))
            .find(|u| u.attribute("id").and_then(|id| id.parse::<i64>().ok()) == Some(user_id))
            .is_some_and(|u| {
                u.children()
                    .filter(|n| n.has_tag_name("Server"))
                    .any(|s| s.attribute("machineIdentifier") == Some(machine_id))
            })
    }
}
