//! 智谱 GLM Coding Plan 限额 TUI 监控工具。

mod api;
mod cli;
mod format;
mod model;
mod tui;

use anyhow::Result;
use clap::Parser;
use cli::Args;

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let config = args.resolve()?;
    let client = api::Client::new(&config.base_url, &config.token)?;

    if config.raw {
        tui::print_raw(&client).await
    } else if config.once {
        tui::run_once(&client).await
    } else {
        let mut app = tui::App::new(client, config.interval);
        app.refresh().await; // 首次抓取，进入 TUI 前已有数据或错误
        tui::run(&mut app).await
    }
}
