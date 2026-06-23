//! 命令行参数与配置解析。

use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Parser;

#[derive(Debug, Clone, Parser)]
#[command(
    name = "zhipu-token-monitor",
    version,
    about = "查询智谱 GLM Coding Plan 限额（5 小时 / 周 / 月 MCP）并以 TUI 展示"
)]
pub struct Args {
    /// API key；不提供则依次读取 ZHIPU_API_KEY / ZAI_API_KEY，再否则交互输入。
    #[arg(short = 'k', long)]
    pub api_key: Option<String>,

    /// 平台预设：zhipu（智谱 CN，默认）或 zai（全球 api.z.ai）。
    #[arg(short, long, default_value = "zhipu")]
    pub platform: String,

    /// 覆盖 API base URL（优先级高于 --platform）。
    #[arg(long)]
    pub base_url: Option<String>,

    /// 自动刷新间隔（秒），最小 5。
    #[arg(short, long, default_value_t = 60)]
    pub interval: u64,

    /// 只抓取一次并打印快照后退出（不进入交互 TUI）。
    #[arg(long)]
    pub once: bool,

    /// 打印限额接口的原始 JSON（调试用），不进入 TUI。
    #[arg(long)]
    pub raw: bool,
}

/// 解析后的运行配置。
pub struct Config {
    pub token: String,
    pub base_url: String,
    pub interval: Duration,
    pub once: bool,
    pub raw: bool,
}

impl Args {
    pub fn resolve(self) -> Result<Config> {
        let base_url = self
            .base_url
            .unwrap_or_else(|| match self.platform.as_str() {
                "zai" => "https://api.z.ai".to_string(),
                _ => "https://open.bigmodel.cn".to_string(), // zhipu 及未知值默认走智谱 CN
            });

        let token = if let Some(k) = self.api_key {
            k
        } else if let Ok(k) = std::env::var("ZHIPU_API_KEY") {
            k
        } else if let Ok(k) = std::env::var("ZHIPUAI_API_KEY") {
            k
        } else if let Ok(k) = std::env::var("ZAI_API_KEY") {
            k
        } else {
            prompt_key()?
        };

        let token = token.trim().to_string();
        if token.is_empty() {
            bail!("API key 为空");
        }

        Ok(Config {
            token,
            base_url,
            interval: Duration::from_secs(self.interval.max(5)),
            once: self.once,
            raw: self.raw,
        })
    }
}

fn prompt_key() -> Result<String> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        bail!(
            "未提供 API key，且当前非交互式终端无法输入。\n\
             请通过 --api-key <KEY> 指定，或设置环境变量 ZHIPU_API_KEY / ZAI_API_KEY。"
        );
    }
    eprint!("请输入 API key（输入不可见）: ");
    let key = rpassword::read_password().context("读取输入失败")?;
    Ok(key)
}
