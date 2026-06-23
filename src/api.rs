//! 智谱 GLM Coding Plan 监控接口的 HTTP 客户端与 serde 类型。
//!
//! 这些端点未在官方公开 API 文档中列出，但被官方插件使用：
//!   GET {base}/api/monitor/usage/quota/limit   —— 限额
//!   GET {base}/api/biz/subscription/list       —— 套餐信息（可选）
//! 鉴权：`Authorization: <token>`（无 Bearer 前缀）。

use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use serde::Deserialize;

use crate::model::PlanInfo;

/// 外层响应包装。
#[derive(Debug, Default, Deserialize)]
#[allow(dead_code)]
pub struct ApiResponse<T> {
    #[serde(default)]
    pub code: Option<i64>,
    #[serde(default)]
    pub data: Option<T>,
    #[serde(default)]
    pub success: Option<bool>,
    #[serde(default)]
    pub msg: Option<String>,
}

/// `data` 中的限额数据。
#[derive(Debug, Default, Deserialize)]
pub struct QuotaData {
    #[serde(default)]
    pub limits: Vec<RawLimit>,
    #[serde(default, rename = "planName")]
    pub plan_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[allow(dead_code)]
pub struct RawLimit {
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub unit: Option<i64>,
    #[serde(default)]
    pub number: Option<i64>,
    #[serde(default)]
    pub usage: Option<f64>,
    #[serde(default, rename = "currentValue")]
    pub current_value: Option<f64>,
    #[serde(default)]
    pub remaining: Option<f64>,
    #[serde(default)]
    pub percentage: Option<f64>,
    #[serde(default, rename = "nextResetTime")]
    pub next_reset_time: Option<i64>,
    #[serde(default, rename = "usageDetails")]
    pub usage_details: Option<Vec<UsageDetail>>,
}

#[derive(Debug, Default, Deserialize)]
#[allow(dead_code)]
pub struct UsageDetail {
    #[serde(default, rename = "modelCode")]
    pub model_code: Option<String>,
    #[serde(default)]
    pub usage: Option<f64>,
}

/// 订阅（套餐）列表条目。
#[derive(Debug, Default, Deserialize)]
#[allow(dead_code)]
pub struct SubscriptionItem {
    #[serde(default, rename = "productName")]
    pub product_name: Option<String>,
    #[serde(default, rename = "nextRenewTime")]
    pub next_renew_time: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default, rename = "inCurrentPeriod")]
    pub in_current_period: Option<bool>,
}

pub struct Client {
    http: reqwest::Client,
    base_url: String,
    token: String,
}

impl Client {
    pub fn new(base_url: &str, token: &str) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(10))
            .user_agent(concat!("zhipu-token-monitor/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
            token: token.trim().to_string(),
        })
    }

    fn req(&self, path: &str) -> reqwest::RequestBuilder {
        let url = format!("{}{path}", self.base_url);
        // 注意：无 "Bearer" 前缀（依官方插件实现）。
        self.http
            .get(&url)
            .header("Authorization", self.token.as_str())
            .header("Accept", "application/json")
    }

    /// 拉取限额数据。
    pub async fn fetch_quota(&self) -> Result<QuotaData> {
        let resp = self
            .req("/api/monitor/usage/quota/limit")
            .send()
            .await
            .context("网络请求失败，请检查网络连接")?;
        let status = resp.status();
        if !status.is_success() {
            return Err(map_status_error(status, resp).await);
        }
        let body: ApiResponse<QuotaData> = resp.json().await.context("解析限额响应失败")?;
        if body.success == Some(false) {
            return Err(anyhow!(
                "接口返回失败：{}",
                body.msg.unwrap_or_else(|| "未知错误".to_string())
            ));
        }
        body.data.ok_or_else(|| anyhow!("响应缺少 data 字段"))
    }

    /// 获取限额接口的原始 JSON（调试/核对字段用）。
    pub async fn fetch_quota_raw(&self) -> Result<serde_json::Value> {
        let resp = self
            .req("/api/monitor/usage/quota/limit")
            .send()
            .await
            .context("网络请求失败，请检查网络连接")?;
        let status = resp.status();
        if !status.is_success() {
            return Err(map_status_error(status, resp).await);
        }
        Ok(resp.json().await.context("解析响应失败")?)
    }

    /// 拉取套餐信息（失败不影响主流程，返回 Ok(None)）。
    pub async fn fetch_subscription(&self) -> Result<Option<PlanInfo>> {
        let resp = match self.req("/api/biz/subscription/list").send().await {
            Ok(r) => r,
            Err(_) => return Ok(None),
        };
        if !resp.status().is_success() {
            return Ok(None);
        }
        let body: ApiResponse<Vec<SubscriptionItem>> = match resp.json().await {
            Ok(b) => b,
            Err(_) => return Ok(None),
        };
        let list = body.data.unwrap_or_default();
        let pick = list
            .iter()
            .find(|s| s.in_current_period == Some(true))
            .or_else(|| list.iter().find(|s| s.status.as_deref() == Some("VALID")))
            .or_else(|| list.first());
        Ok(pick.map(|s| PlanInfo {
            name: s.product_name.clone(),
            renew: s.next_renew_time.clone(),
        }))
    }
}

/// 把非 2xx 状态码映射为友好错误（响应体不含 token，可截断展示）。
async fn map_status_error(status: reqwest::StatusCode, resp: reqwest::Response) -> anyhow::Error {
    let code = status.as_u16();
    let body = resp.text().await.unwrap_or_default();
    let snippet: String = body.chars().take(160).collect();
    let detail = if snippet.trim().is_empty() {
        String::new()
    } else {
        format!("（{snippet}）")
    };
    let msg = match code {
        401 | 403 => format!("鉴权失败（HTTP {code}）：API key 无效或无权限。{detail}"),
        404 => format!("接口不存在（HTTP 404）：该平台/套餐可能不支持此查询。{detail}"),
        429 => format!("请求过于频繁（HTTP 429），请稍后再试。{detail}"),
        c if c >= 500 => format!("服务器错误（HTTP {code}），请稍后再试。{detail}"),
        _ => format!("请求失败（HTTP {code}）。{detail}"),
    };
    anyhow!(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// openusage 文档中记录的真实样例响应。
    const SAMPLE: &str = r#"{
        "code": 200,
        "data": {
            "limits": [
                {"type":"TOKENS_LIMIT","unit":3,"number":5,"usage":800000000,"currentValue":127694464,"remaining":672305536,"percentage":15,"nextResetTime":1770648402389},
                {"type":"TIME_LIMIT","unit":5,"number":1,"usage":4000,"currentValue":1828,"remaining":2172,"percentage":45,"usageDetails":[{"modelCode":"search-prime","usage":1433},{"modelCode":"web-reader","usage":462},{"modelCode":"zread","usage":0}]}
            ]
        },
        "success": true
    }"#;

    #[test]
    fn parse_quota_sample() {
        let resp: ApiResponse<QuotaData> = serde_json::from_str(SAMPLE).unwrap();
        assert_eq!(resp.code, Some(200));
        let data = resp.data.expect("data");
        assert_eq!(data.limits.len(), 2);

        let t = &data.limits[0];
        assert_eq!(t.kind.as_deref(), Some("TOKENS_LIMIT"));
        assert_eq!(t.unit, Some(3));
        assert_eq!(t.number, Some(5));
        assert_eq!(t.usage, Some(800_000_000.0));
        assert_eq!(t.current_value, Some(127_694_464.0));
        assert_eq!(t.percentage, Some(15.0));
        assert_eq!(t.next_reset_time, Some(1_770_648_402_389));

        let m = &data.limits[1];
        assert_eq!(m.kind.as_deref(), Some("TIME_LIMIT"));
        assert_eq!(m.usage, Some(4000.0));
        assert_eq!(m.current_value, Some(1828.0));
        assert_eq!(m.percentage, Some(45.0));
        let details = m.usage_details.as_ref().expect("usageDetails");
        assert_eq!(details.len(), 3);
        assert_eq!(details[0].model_code.as_deref(), Some("search-prime"));
        assert_eq!(details[0].usage, Some(1433.0));
    }

    #[test]
    fn tolerate_missing_fields() {
        // 缺字段时应给出默认值而非报错。
        let json = r#"{"data":{"limits":[{"type":"TOKENS_LIMIT"}]}}"#;
        let resp: ApiResponse<QuotaData> = serde_json::from_str(json).unwrap();
        let l = &resp.data.unwrap().limits[0];
        assert_eq!(l.kind.as_deref(), Some("TOKENS_LIMIT"));
        assert_eq!(l.usage, None);
        assert_eq!(l.percentage, None);
    }
}
