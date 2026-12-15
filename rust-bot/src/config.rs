use anyhow::{Context, Result};
use std::env;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub discord_token: String,
    pub enable_web: bool,
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
    pub public_site_url: String,
    pub web_bind_addr: String,
    pub local_http_port: u16,
    pub session_secret: Vec<u8>,
    pub frontend_dist_dir: PathBuf,
    pub data_dir: PathBuf,
    pub nodelink_url: String,
    pub nodelink_password: String,
    pub gemini_api_key: Option<String>,
    pub virustotal_api_key: Option<String>,
    pub fish_audio_api_key: Option<String>,
    pub fish_audio_voice_id: Option<String>,
    pub fish_audio_model: Option<String>,
}

impl AppConfig {
    pub fn from_env() -> Result<Self> {
        let discord_token =
            env::var("DISCORD_TOKEN").context("DISCORD_TOKEN environment variable is required")?;
        let enable_web = matches!(
            env::var("ENABLE_WEB").unwrap_or_else(|_| "false".to_string()).to_lowercase().as_str(),
            "1" | "true" | "yes"
        );
        let client_id = env::var("DISCORD_CLIENT_ID").unwrap_or_default();
        let client_secret = env::var("DISCORD_CLIENT_SECRET").unwrap_or_default();
        let fly_app_url = env::var("FLY_APP_NAME")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .map(|app| format!("https://{app}.fly.dev"));
        let public_site_url = env::var("PUBLIC_SITE_URL")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .or_else(|| fly_app_url.clone())
            .unwrap_or_else(|| "https://vivian.lat".to_string());
        let redirect_uri = env::var("DISCORD_REDIRECT_URI")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .or_else(|| fly_app_url.map(|base| format!("{base}/auth/callback")))
            .unwrap_or_else(|| "http://localhost:3000/auth/callback".to_string());
        let port = env::var("PORT").unwrap_or_else(|_| "8080".to_string());
        let local_http_port = port.parse::<u16>().unwrap_or(8080);
        let web_bind_addr =
            env::var("WEB_BIND_ADDR").unwrap_or_else(|_| format!("0.0.0.0:{port}"));

        let secret_str = env::var("SESSION_SECRET").unwrap_or_else(|_| {
            uuid::Uuid::new_v4().to_string() + &uuid::Uuid::new_v4().to_string()
        });

        let frontend_dist_dir = PathBuf::from(
            env::var("FRONTEND_DIST_DIR").unwrap_or_else(|_| "../dist".to_string()),
        );
        let data_dir =
            PathBuf::from(env::var("DATA_DIR").unwrap_or_else(|_| "./data".to_string()));
        let nodelink_url = env::var("NODELINK_URL")
            .or_else(|_| env::var("LAVALINK_URL"))
            .unwrap_or_else(|_| "http://127.0.0.1:2333".to_string());
        let nodelink_password = env::var("NODELINK_PASSWORD")
            .or_else(|_| env::var("LAVALINK_PASSWORD"))
            .unwrap_or_else(|_| "vivian-nodelink-local".to_string());
        let gemini_api_key = env::var("GEMINI_API_KEY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let virustotal_api_key = env::var("VIRUSTOTAL_API_KEY")
            .or_else(|_| env::var("VT_API_KEY"))
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let fish_audio_api_key = env::var("FISH_AUDIO_API_KEY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let fish_audio_voice_id = env::var("FISH_AUDIO_VOICE_ID")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let fish_audio_model = env::var("FISH_AUDIO_MODEL")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        Ok(Self {
            discord_token,
            enable_web,
            client_id,
            client_secret,
            redirect_uri,
            public_site_url,
            web_bind_addr,
            local_http_port,
            session_secret: secret_str.into_bytes(),
            frontend_dist_dir,
            data_dir,
            nodelink_url,
            nodelink_password,
            gemini_api_key,
            virustotal_api_key,
            fish_audio_api_key,
            fish_audio_voice_id,
            fish_audio_model,
        })
    }
}
