use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_REGION: &str = "ap-bangkok";
pub const DEFAULT_TEMPLATE: &str = "lt-3tb7myfk";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub secret_id: String,
    pub secret_key: String,
    pub region: String,
    pub launch_template_id: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            secret_id: String::new(),
            secret_key: String::new(),
            region: DEFAULT_REGION.to_string(),
            launch_template_id: DEFAULT_TEMPLATE.to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SavedState {
    pub id: String,
    pub status: String,
    pub vless: String,
    pub output: String,
}

pub struct LocalStore {
    base_dir: PathBuf,
}

impl LocalStore {
    pub fn new(base_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&base_dir);
        Self { base_dir }
    }

    fn config_path(&self) -> PathBuf {
        self.base_dir.join("config.json")
    }

    fn state_path(&self) -> PathBuf {
        self.base_dir.join("state.json")
    }

    pub fn load_config(&self) -> AppConfig {
        read_json(&self.config_path()).unwrap_or_default()
    }

    pub fn save_config(&self, cfg: &AppConfig) -> Result<(), String> {
        write_json(&self.config_path(), cfg)
    }

    pub fn load_state(&self) -> SavedState {
        read_json(&self.state_path()).unwrap_or_default()
    }

    pub fn save_state(&self, state: &SavedState) -> Result<(), String> {
        write_json(&self.state_path(), state)
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn write_json<T: Serialize>(path: &Path, val: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(val).map_err(|e| format!("JSON 序列化失败: {e}"))?;
    fs::write(path, text).map_err(|e| format!("写入 {} 失败: {e}", path.display()))
}

pub fn extract_vless(output: &str) -> String {
    output
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("vless://"))
        .unwrap_or_default()
        .to_string()
}

/// Parses Tencent Cloud `SecretKey.csv` content (supports UTF-8 BOM and header row).
pub fn parse_secret_csv(input: &str) -> Result<(String, String), String> {
    let cleaned = input.trim_start_matches('\u{feff}');
    let lines: Vec<&str> = cleaned
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return Err("CSV 内容为空".to_string());
    }

    let mut secret_id_idx = 0usize;
    let mut secret_key_idx = 1usize;
    let mut data_line = lines[0];

    if lines[0].to_lowercase().contains("secretid") {
        let headers: Vec<String> = lines[0]
            .split(',')
            .map(|h| h.trim().trim_matches('"').to_lowercase())
            .collect();
        if let Some(idx) = headers.iter().position(|h| h == "secretid") {
            secret_id_idx = idx;
        }
        if let Some(idx) = headers.iter().position(|h| h == "secretkey") {
            secret_key_idx = idx;
        }
        data_line = *lines
            .get(1)
            .ok_or_else(|| "CSV 只有表头，缺少密钥行".to_string())?;
    }

    let cols: Vec<String> = data_line
        .split(',')
        .map(|c| c.trim().trim_matches('"').to_string())
        .collect();
    let sid = cols
        .get(secret_id_idx)
        .cloned()
        .unwrap_or_default();
    let skey = cols
        .get(secret_key_idx)
        .cloned()
        .unwrap_or_default();

    if sid.is_empty() || skey.is_empty() {
        return Err("未能从 CSV 中解析出有效的 SecretId / SecretKey".to_string());
    }
    Ok((sid, skey))
}
