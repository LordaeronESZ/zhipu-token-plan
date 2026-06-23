//! 交互式 TUI 仪表盘（ratatui + crossterm）与一次性快照渲染。

use std::io::{self, Stdout};
use std::time::{Duration, Instant};

use anyhow::Result;
use chrono::Local;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Gauge, Paragraph},
};
use unicode_width::UnicodeWidthStr;

use crate::api::Client;
use crate::format;
use crate::model::{Limit, LimitKind, PlanInfo, order_key};

type Tui = Terminal<CrosstermBackend<Stdout>>;

/// 主面板里的单行渲染单元。
enum Row {
    Line(Line<'static>),
    Gauge {
        pct: f64,
        label: String,
        color: Color,
    },
    Blank,
}

pub struct App {
    client: Client,
    interval: Duration,
    limits: Vec<Limit>,
    plan: Option<PlanInfo>,
    last_updated: Option<chrono::DateTime<Local>>,
    error: Option<String>,
    loading: bool,
    scroll: usize,
    max_scroll: usize,
    next_refresh: Instant,
    quit: bool,
}

impl App {
    pub fn new(client: Client, interval: Duration) -> Self {
        Self {
            client,
            interval,
            limits: Vec::new(),
            plan: None,
            last_updated: None,
            error: None,
            loading: true,
            scroll: 0,
            max_scroll: 0,
            next_refresh: Instant::now(),
            quit: false,
        }
    }

    pub async fn refresh(&mut self) {
        self.loading = true;
        match self.client.fetch_quota().await {
            Ok(q) => {
                let plan_name_from_quota = q.plan_name.clone();
                let mut limits: Vec<Limit> = q.limits.iter().map(Limit::from_raw).collect();
                limits.sort_by_key(|l| order_key(&l.kind));
                self.limits = limits;
                self.plan = Some(PlanInfo {
                    name: plan_name_from_quota.clone(),
                    renew: None,
                });

                if let Ok(Some(sub)) = self.client.fetch_subscription().await {
                    self.plan = Some(PlanInfo {
                        name: plan_name_from_quota.or(sub.name),
                        renew: sub.renew,
                    });
                }
                self.error = None;
                self.last_updated = Some(Local::now());
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        self.loading = false;
        self.next_refresh = Instant::now() + self.interval;
    }

    fn handle_key(&mut self, key: event::KeyEvent) {
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => self.quit = true,
            KeyCode::Char('r') => self.next_refresh = Instant::now(),
            KeyCode::Down | KeyCode::Char('j') => {
                self.scroll = self.scroll.saturating_add(1).min(self.max_scroll);
            }
            KeyCode::Up | KeyCode::Char('k') => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(5).min(self.max_scroll),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(5),
            KeyCode::Home => self.scroll = 0,
            KeyCode::End => self.scroll = self.max_scroll,
            _ => {}
        }
    }

    fn build_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        if self.limits.is_empty() {
            let msg = if self.loading {
                "加载中…"
            } else {
                "暂无限额数据"
            };
            rows.push(Row::Line(Line::from(format!("  {msg}"))));
            return rows;
        }
        for (i, lim) in self.limits.iter().enumerate() {
            if i > 0 {
                rows.push(Row::Blank);
            }
            // 标题行：标签 + 百分比 + 周期
            rows.push(Row::Line(Line::from(vec![
                Span::styled(
                    format!("  {} ", lim.label),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{:>5.0}%", lim.pct),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("   · {}", lim.window),
                    Style::default().fg(Color::DarkGray),
                ),
            ])));
            // 进度条
            rows.push(Row::Gauge {
                pct: lim.pct,
                label: format!("{:.0}%", lim.pct),
                color: threshold_color(lim.pct),
            });
            // 用量 + 重置
            let reset = match lim.next_reset {
                Some(dt) => format!("剩余 {}", format::fmt_countdown(dt)),
                None => "—".to_string(),
            };
            // token 限额（5h / 周）在真实接口里常只回百分比而无绝对用量（total == 0），
            // 此时不展示 "0 / 0"（会误导），仅展示重置倒计时。
            if lim.total > 0.0 {
                let (used, total) = if lim.is_token_kind() {
                    (format::fmt_tokens(lim.used), format::fmt_tokens(lim.total))
                } else {
                    (format::fmt_count(lim.used), format::fmt_count(lim.total))
                };
                rows.push(Row::Line(Line::from(vec![
                    Span::raw(format!("    {used} / {total}")),
                    Span::raw("       "),
                    Span::styled(reset, Style::default().fg(Color::Cyan)),
                ])));
            } else {
                rows.push(Row::Line(Line::from(vec![
                    Span::raw("    "),
                    Span::styled(reset, Style::default().fg(Color::Cyan)),
                ])));
            }
            // MCP 各工具明细
            if matches!(lim.kind, LimitKind::MonthlyMcp) {
                for d in &lim.details {
                    rows.push(Row::Line(Line::from(vec![
                        Span::raw(format!("      · {:<14}", d.code)),
                        Span::raw(format::fmt_count(d.usage)),
                    ])));
                }
            }
        }
        rows
    }

    fn draw(&mut self, frame: &mut Frame<'_>) {
        let area = frame.area();
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(5),
                Constraint::Min(0),
                Constraint::Length(4),
            ])
            .split(area);
        self.draw_title(frame, chunks[0]);
        self.draw_main(frame, chunks[1]);
        self.draw_footer(frame, chunks[2]);
    }

    fn draw_title(&self, frame: &mut Frame<'_>, area: Rect) {
        let plan = self
            .plan
            .as_ref()
            .and_then(|p| p.name.clone())
            .unwrap_or_else(|| "未知套餐".to_string());
        let title = format!(" GLM Coding Plan · {plan} ");
        let block = Block::default().borders(Borders::ALL).title(title);
        let mut lines = Vec::new();
        if let Some(renew) = self.plan.as_ref().and_then(|p| p.renew.clone()) {
            lines.push(Line::from(format!(" 续费日期：{renew}")));
        }
        if let Some(t) = self.last_updated {
            lines.push(Line::from(format!(" 数据更新：{}", format::fmt_local(t))));
        } else if self.loading {
            lines.push(Line::from(" 数据更新：加载中…"));
        }
        frame.render_widget(Paragraph::new(lines).block(block), area);
    }

    fn draw_main(&mut self, frame: &mut Frame<'_>, area: Rect) {
        let block = Block::default()
            .borders(Borders::ALL)
            .title(" 限额 / Quota Limits ");
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let rows = self.build_rows();
        let visible = inner.height as usize;
        self.max_scroll = rows.len().saturating_sub(visible);
        if self.scroll > self.max_scroll {
            self.scroll = self.max_scroll;
        }
        let start = self.scroll;

        let mut y = inner.y;
        for row in rows.into_iter().skip(start) {
            if y >= inner.bottom() {
                break;
            }
            let r = Rect {
                x: inner.x,
                y,
                width: inner.width,
                height: 1,
            };
            match row {
                Row::Line(line) => frame.render_widget(Paragraph::new(line), r),
                Row::Gauge { pct, label, color } => {
                    let g = Gauge::default()
                        .block(Block::default())
                        .gauge_style(Style::default().fg(color).bg(Color::Black))
                        .percent(pct.round().clamp(0.0, 100.0) as u16)
                        .label(label.as_str());
                    frame.render_widget(g, r);
                }
                Row::Blank => {}
            }
            y += 1;
        }
    }

    fn draw_footer(&self, frame: &mut Frame<'_>, area: Rect) {
        let block = Block::default().borders(Borders::ALL);
        let mut lines = Vec::new();
        if let Some(err) = &self.error {
            lines.push(Line::from(Span::styled(
                format!(" ⚠ {err}"),
                Style::default().fg(Color::Red),
            )));
        } else {
            let secs = self
                .next_refresh
                .saturating_duration_since(Instant::now())
                .as_secs();
            let suffix = if self.loading {
                "（刷新中…）"
            } else {
                ""
            };
            lines.push(Line::from(format!(" 下次自动刷新 {secs}s{suffix} ")));
        }
        lines.push(Line::from(Span::styled(
            " r 刷新 · ↑↓ 滚动 · q/Esc 退出 ",
            Style::default().fg(Color::DarkGray),
        )));
        frame.render_widget(Paragraph::new(lines).block(block), area);
    }
}

/// 进入全屏 TUI 并运行事件循环。
pub async fn run(app: &mut App) -> Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    // panic 安全：即使 panic 也恢复终端。
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        default_hook(info);
    }));

    let result = main_loop(&mut terminal, app).await;

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}

async fn main_loop(terminal: &mut Tui, app: &mut App) -> Result<()> {
    while !app.quit {
        terminal.draw(|f| app.draw(f))?;

        let remaining = app.next_refresh.saturating_duration_since(Instant::now());
        let poll_dur = remaining.min(Duration::from_millis(500));

        if event::poll(poll_dur)? {
            while event::poll(Duration::ZERO)? {
                if let Event::Key(key) = event::read()? {
                    if key.kind == KeyEventKind::Press {
                        app.handle_key(key);
                    }
                }
            }
        }

        if !app.loading && Instant::now() >= app.next_refresh {
            app.refresh().await;
        }
    }
    Ok(())
}

/// 一次性抓取并打印纯文本快照（无需 TTY）。
pub async fn run_once(client: &Client) -> Result<()> {
    let q = client.fetch_quota().await?;
    let plan_name = q.plan_name.clone();
    let mut limits: Vec<Limit> = q.limits.iter().map(Limit::from_raw).collect();
    limits.sort_by_key(|l| order_key(&l.kind));
    let plan = match client.fetch_subscription().await {
        Ok(Some(sub)) => PlanInfo {
            name: plan_name.or(sub.name),
            renew: sub.renew,
        },
        _ => PlanInfo {
            name: plan_name,
            renew: None,
        },
    };
    print_snapshot(&limits, &plan);
    Ok(())
}

/// 打印限额接口的原始 JSON（调试/排查用，便于核对字段名）。
pub async fn print_raw(client: &Client) -> Result<()> {
    let v = client.fetch_quota_raw().await?;
    println!("{}", serde_json::to_string_pretty(&v)?);
    Ok(())
}

fn print_snapshot(limits: &[Limit], plan: &PlanInfo) {
    let width = 54usize;
    let inner = width.saturating_sub(4);
    let pad = |s: &str| {
        let w = UnicodeWidthStr::width(s);
        let p = inner.saturating_sub(w);
        format!("│ {s}{} │", " ".repeat(p))
    };
    let name = plan.name.clone().unwrap_or_else(|| "未知套餐".to_string());
    println!("╭{}╮", "─".repeat(inner + 2));
    println!("{}", pad(&format!(" GLM Coding Plan · {name} ")));
    if let Some(r) = &plan.renew {
        println!("{}", pad(&format!(" 续费日期：{r}")));
    }
    println!("├{}┤", "─".repeat(inner + 2));
    if limits.is_empty() {
        println!("{}", pad(" 暂无限额数据"));
    }
    for lim in limits {
        println!(
            "{}",
            pad(&format!(
                " {}   {:.0}%   ({})",
                lim.label, lim.pct, lim.window
            ))
        );
        let reset = match lim.next_reset {
            Some(dt) => format!("剩余 {}", format::fmt_countdown(dt)),
            None => "—".to_string(),
        };
        // 无绝对用量（token 限额常只回百分比）时，不打印误导性的 "0 / 0"。
        if lim.total > 0.0 {
            let (used, total) = if lim.is_token_kind() {
                (format::fmt_tokens(lim.used), format::fmt_tokens(lim.total))
            } else {
                (format::fmt_count(lim.used), format::fmt_count(lim.total))
            };
            println!("{}", pad(&format!("    {used} / {total}      {reset}")));
        } else {
            println!("{}", pad(&format!("    {reset}")));
        }
        println!("{}", pad(&bar(lim.pct, inner.saturating_sub(4))));
        if matches!(lim.kind, LimitKind::MonthlyMcp) {
            for d in &lim.details {
                println!(
                    "{}",
                    pad(&format!(
                        "      · {}  {}",
                        d.code,
                        format::fmt_count(d.usage)
                    ))
                );
            }
        }
    }
    println!("╰{}╯", "─".repeat(inner + 2));
}

fn bar(pct: f64, width: usize) -> String {
    let filled = ((pct / 100.0) * width as f64).round() as usize;
    let filled = filled.min(width);
    let mut s = String::from("▕");
    s.push_str(&"█".repeat(filled));
    s.push_str(&"░".repeat(width - filled));
    s.push('▏');
    s
}

fn threshold_color(pct: f64) -> Color {
    if pct >= 85.0 {
        Color::Red
    } else if pct >= 60.0 {
        Color::Yellow
    } else {
        Color::Green
    }
}

#[cfg(test)]
mod tests {
    //! 用文档样例数据验证快照渲染（`cargo test snapshot -- --nocapture` 可看输出）。
    use super::*;
    use crate::model::{Limit, LimitKind, ToolDetail};
    use chrono::{Duration, Local};

    fn sample_limits() -> Vec<Limit> {
        vec![
            Limit {
                kind: LimitKind::FiveHour,
                label: "5 小时限额".into(),
                window: "5 小时".into(),
                used: 127_694_464.0,
                total: 800_000_000.0,
                pct: 15.0,
                next_reset: Some(Local::now() + Duration::minutes(222)),
                details: vec![],
            },
            Limit {
                kind: LimitKind::Weekly,
                label: "周限额".into(),
                window: "1 周".into(),
                // 真实接口里 token 限额（5h / 周）常只回百分比而无绝对用量 → total == 0，
                // 此处演示该分支：不显示 "0 / 0"，仅显示重置倒计时。
                used: 0.0,
                total: 0.0,
                pct: 52.0,
                next_reset: Some(Local::now() + Duration::days(4) + Duration::hours(12)),
                details: vec![],
            },
            Limit {
                kind: LimitKind::MonthlyMcp,
                label: "月 MCP 限额".into(),
                window: "1 月".into(),
                used: 1828.0,
                total: 4000.0,
                pct: 45.0,
                next_reset: None,
                details: vec![
                    ToolDetail {
                        code: "search-prime".into(),
                        usage: 1433.0,
                    },
                    ToolDetail {
                        code: "web-reader".into(),
                        usage: 462.0,
                    },
                ],
            },
        ]
    }

    #[test]
    fn snapshot_renders_sample() {
        // 真正目的：`--nocapture` 时肉眼查看排版。此处附一个格式化断言兜底。
        print_snapshot(
            &sample_limits(),
            &PlanInfo {
                name: Some("GLM Coding Pro".into()),
                renew: Some("2026-07-12".into()),
            },
        );
        assert!(format::fmt_tokens(127_694_464.0).contains('M'));
    }
}
