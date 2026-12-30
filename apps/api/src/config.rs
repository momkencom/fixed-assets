use std::env;
#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub port: u16,
    pub web_origin: String,
    pub cookie_secure: bool,
    pub bootstrap_username: Option<String>,
    pub bootstrap_password: Option<String>,
}
impl Config {
    pub fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self {
            database_url: env::var("DATABASE_URL")?,
            port: env::var("API_PORT")
                .unwrap_or_else(|_| "8080".into())
                .parse()?,
            web_origin: env::var("WEB_ORIGIN").unwrap_or_else(|_| "http://localhost:5173".into()),
            cookie_secure: env::var("COOKIE_SECURE")
                .map(|v| v == "true")
                .unwrap_or(false),
            bootstrap_username: env::var("BOOTSTRAP_ADMIN_USERNAME").ok(),
            bootstrap_password: env::var("BOOTSTRAP_ADMIN_PASSWORD").ok(),
        })
    }
}
