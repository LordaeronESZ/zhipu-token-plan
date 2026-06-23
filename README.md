# zhipu-token-monitor

一个用 Rust 编写的 CLI/TUI 工具：输入智谱 GLM Coding Plan 的 API key，抓取并展示该套餐的限额信息（**5 小时限额 / 周限额 / 月 MCP 限额**），以实时刷新的 TUI 仪表盘呈现。

## 功能

- 📊 展示三项限额及使用百分比、进度条（按用量着色：绿/黄/红）
- ⏰ 自动刷新（默认 60s，可调），`r` 手动刷新，`↑/↓` 滚动，`q`/`Esc` 退出
- 🏷️ 显示套餐名（Lite/Pro/Max…）与续费日期
- 🔧 月 MCP 限额下展示各工具（search-prime / web-reader / zread）用量明细
- 🌍 支持智谱 CN（`open.bigmodel.cn`，默认）与全球 Z.AI（`api.z.ai`）
- 🖥️ `--once` 模式：抓取一次并打印纯文本快照（适合脚本 / 非 TTY）
- 🔐 API key 来源：`--api-key` → 环境变量 → 交互式隐藏输入

## 安装与构建

```bash
cargo build --release
# 二进制位于 target/release/zhipu-token-monitor
```

> 使用 rustls（无 OpenSSL 系统依赖）。需要 Rust 1.85+（edition 2024）。

## 用法

```bash
# 交互式 TUI（默认）
./target/release/zhipu-token-monitor --api-key YOUR_KEY

# 或用环境变量
export ZHIPU_API_KEY=YOUR_KEY
./target/release/zhipu-token-monitor

# 一次性快照（非交互）
./target/release/zhipu-token-monitor --api-key YOUR_KEY --once

# 全球 Z.AI 平台
./target/release/zhipu-token-monitor --api-key YOUR_KEY --platform zai

# 自定义刷新间隔
./target/release/zhipu-token-monitor --interval 30
```

### 命令行参数

| 参数 | 说明 |
| --- | --- |
| `-k, --api-key <KEY>` | API key（否则读 `ZHIPU_API_KEY`/`ZHIPUAI_API_KEY`/`ZAI_API_KEY`，再否则交互输入） |
| `-p, --platform <zhipu\|zai>` | 平台预设，默认 `zhipu`（智谱 CN） |
| `--base-url <URL>` | 覆盖 API base URL（优先级高于 `--platform`） |
| `-i, --interval <SEC>` | 自动刷新间隔（秒），默认 60，最小 5 |
| `--once` | 只抓取一次并打印快照后退出 |

## TUI 按键

| 按键 | 功能 |
| --- | --- |
| `r` | 立即刷新 |
| `↑`/`↓` 或 `j`/`k` | 上下滚动 |
| `PgUp`/`PgDn`、`Home`/`End` | 翻页 / 顶部 / 底部 |
| `q` 或 `Esc` | 退出 |

## 关于数据来源

本工具查询的是智谱/Z.AI 内部监控接口（未被官方公开 API 文档收录，但被官方插件使用）：

- `GET /api/monitor/usage/quota/limit` —— 限额（5 小时令牌窗 / 月 MCP 调用 / 周限额）
- `GET /api/biz/subscription/list` —— 套餐名与续费日期（可选，失败不影响主流程）

**鉴权**：`Authorization: <token>`，**无 `Bearer` 前缀**（依官方 `zai-coding-plugins` 实现）。

### 周限额的兜底逻辑

接口返回的 `limits[]` 数组里，5 小时限额为 `type: "TOKENS_LIMIT"`、月 MCP 限额为 `type: "TIME_LIMIT"`；周限额的确切 `type` 字符串尚未被任何公开资料记录。因此本工具会：

1. 渲染数组里的**所有限额**条目；
2. 对 `TOKENS_LIMIT`/`TIME_LIMIT` 打友好标签；
3. 对其它条目按周期（`unit`+`number`）推断：窗口为「7 天」或「1 周」时标记为「周限额」，否则原样回显 `type`。

这意味着无论周限额的真实 `type` 是什么都会被显示出来。若你看到周限额以「其它限额 (XXX)」的形式出现，可据此反馈以便精确适配。

## 许可

MIT
