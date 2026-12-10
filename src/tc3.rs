use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

type HmacSha256 = Hmac<Sha256>;

pub const XRAY_INSTALL_SCRIPT: &str = include_str!("../scripts/xray-reality-install.sh");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceInfo {
    pub instance_id: String,
    pub instance_state: String,
    pub public_ips: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TaskInfo {
    pub status: String,
    pub output: String,
}

#[derive(Clone)]
pub struct TencentClient {
    http: Client,
    secret_id: String,
    secret_key: String,
    region: String,
}

impl TencentClient {
    pub fn new(secret_id: String, secret_key: String, region: String) -> Result<Self, String> {
        let http = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| format!("HTTP 客户端初始化失败: {e}"))?;
        Ok(Self {
            http,
            secret_id: secret_id.trim().to_string(),
            secret_key: secret_key.trim().to_string(),
            region: region.trim().to_string(),
        })
    }

    fn sha256_hex(data: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(data);
        hex::encode(hasher.finalize())
    }

    fn hmac_sha256(key: &[u8], msg: &[u8]) -> Vec<u8> {
        let mut mac = HmacSha256::new_from_slice(key).expect("HMAC key length is valid");
        mac.update(msg);
        mac.finalize().into_bytes().to_vec()
    }

    fn request(
        &self,
        service: &str,
        host: &str,
        version: &str,
        action: &str,
        payload: Value,
    ) -> Result<Value, String> {
        if self.secret_id.is_empty() || self.secret_key.is_empty() {
            return Err("请先配置腾讯云 SecretId 和 SecretKey".to_string());
        }

        let body = serde_json::to_string(&payload).map_err(|e| format!("序列化请求失败: {e}"))?;
        let now = Utc::now();
        let timestamp = now.timestamp();
        let date = now.format("%Y-%m-%d").to_string();

        let content_type = "application/json; charset=utf-8";
        let action_lower = action.to_lowercase();
        let canonical_headers = format!(
            "content-type:{content_type}\nhost:{host}\nx-tc-action:{action_lower}\n"
        );
        let signed_headers = "content-type;host;x-tc-action";
        let hashed_payload = Self::sha256_hex(body.as_bytes());
        let canonical_request = format!(
            "POST\n/\n\n{canonical_headers}\n{signed_headers}\n{hashed_payload}"
        );

        let credential_scope = format!("{date}/{service}/tc3_request");
        let hashed_canonical = Self::sha256_hex(canonical_request.as_bytes());
        let string_to_sign = format!(
            "TC3-HMAC-SHA256\n{timestamp}\n{credential_scope}\n{hashed_canonical}"
        );

        let secret_date = Self::hmac_sha256(
            format!("TC3{}", self.secret_key).as_bytes(),
            date.as_bytes(),
        );
        let secret_service = Self::hmac_sha256(&secret_date, service.as_bytes());
        let secret_signing = Self::hmac_sha256(&secret_service, b"tc3_request");
        let signature = hex::encode(Self::hmac_sha256(&secret_signing, string_to_sign.as_bytes()));

        let authorization = format!(
            "TC3-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
            self.secret_id, credential_scope, signed_headers, signature
        );

        let url = format!("https://{host}/");
        let resp = self
            .http
            .post(&url)
            .header("Authorization", authorization)
            .header("Content-Type", content_type)
            .header("Host", host)
            .header("X-TC-Action", action)
            .header("X-TC-Timestamp", timestamp.to_string())
            .header("X-TC-Version", version)
            .header("X-TC-Region", &self.region)
            .body(body)
            .send()
            .map_err(|e| format!("请求 {action} 网络失败: {e}"))?;

        let status = resp.status();
        let text = resp
            .text()
            .map_err(|e| format!("读取 {action} 响应失败: {e}"))?;
        if !status.is_success() {
            return Err(format!("{action} HTTP {status}: {text}"));
        }

        let json_val: Value =
            serde_json::from_str(&text).map_err(|e| format!("解析 {action} JSON 失败: {e}"))?;
        let response = json_val
            .get("Response")
            .ok_or_else(|| format!("{action} 响应缺少 Response 字段"))?;

        if let Some(err) = response.get("Error") {
            let code = err
                .get("Code")
                .and_then(Value::as_str)
                .unwrap_or("UnknownError");
            let msg = err
                .get("Message")
                .and_then(Value::as_str)
                .unwrap_or("未知错误");
            return Err(format!("{action} 失败 [{code}]: {msg}"));
        }

        Ok(response.clone())
    }

    pub fn run_instances(&self, launch_template_id: &str) -> Result<String, String> {
        let resp = self.request(
            "cvm",
            "cvm.tencentcloudapi.com",
            "2017-03-12",
            "RunInstances",
            json!({
                "LaunchTemplate": {
                    "LaunchTemplateId": launch_template_id.trim()
                }
            }),
        )?;
        resp.get("InstanceIdSet")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .ok_or_else(|| "RunInstances 未返回实例 ID".to_string())
    }

    pub fn terminate_instances(&self, instance_id: &str) -> Result<(), String> {
        self.request(
            "cvm",
            "cvm.tencentcloudapi.com",
            "2017-03-12",
            "TerminateInstances",
            json!({
                "InstanceIds": [instance_id.trim()]
            }),
        )?;
        Ok(())
    }

    pub fn describe_instances(&self) -> Result<Vec<InstanceInfo>, String> {
        let resp = self.request(
            "cvm",
            "cvm.tencentcloudapi.com",
            "2017-03-12",
            "DescribeInstances",
            json!({}),
        )?;
        let mut list = Vec::new();
        if let Some(arr) = resp.get("InstanceSet").and_then(Value::as_array) {
            for item in arr {
                let instance_id = item
                    .get("InstanceId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let instance_state = item
                    .get("InstanceState")
                    .and_then(Value::as_str)
                    .unwrap_or("UNKNOWN")
                    .to_string();
                let public_ips = item
                    .get("PublicIpAddresses")
                    .and_then(Value::as_array)
                    .map(|ips| {
                        ips.iter()
                            .filter_map(Value::as_str)
                            .map(ToString::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                list.push(InstanceInfo {
                    instance_id,
                    instance_state,
                    public_ips,
                });
            }
        }
        Ok(list)
    }

    pub fn is_tat_agent_online(&self, instance_id: &str) -> Result<bool, String> {
        let resp = self.request(
            "tat",
            "tat.tencentcloudapi.com",
            "2020-10-28",
            "DescribeAutomationAgentStatus",
            json!({
                "InstanceIds": [instance_id.trim()]
            }),
        )?;
        let online = resp
            .get("AutomationAgentSet")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter().any(|agent| {
                    agent.get("AgentStatus").and_then(Value::as_str) == Some("Online")
                })
            })
            .unwrap_or(false);
        Ok(online)
    }

    pub fn run_tat_script(&self, instance_id: &str, script: &str) -> Result<String, String> {
        let encoded = BASE64.encode(script.as_bytes());
        let resp = self.request(
            "tat",
            "tat.tencentcloudapi.com",
            "2020-10-28",
            "RunCommand",
            json!({
                "Content": encoded,
                "InstanceIds": [instance_id.trim()],
                "Timeout": 300
            }),
        )?;
        resp.get("InvocationId")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .ok_or_else(|| "RunCommand 未返回 InvocationId".to_string())
    }

    pub fn describe_invocation_task(&self, invocation_id: &str) -> Result<Option<TaskInfo>, String> {
        let resp = self.request(
            "tat",
            "tat.tencentcloudapi.com",
            "2020-10-28",
            "DescribeInvocationTasks",
            json!({
                "Filters": [
                    {
                        "Name": "invocation-id",
                        "Values": [invocation_id]
                    }
                ],
                "HideOutput": false
            }),
        )?;
        let Some(task) = resp
            .get("InvocationTaskSet")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
        else {
            return Ok(None);
        };

        let status = task
            .get("TaskStatus")
            .and_then(Value::as_str)
            .unwrap_or("PENDING")
            .to_string();

        let output = task
            .get("TaskResult")
            .and_then(|r| r.get("Output"))
            .and_then(Value::as_str)
            .map(|b64| {
                BASE64
                    .decode(b64.as_bytes())
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                    .unwrap_or_else(|_| b64.to_string())
            })
            .unwrap_or_default();

        Ok(Some(TaskInfo { status, output }))
    }
}
