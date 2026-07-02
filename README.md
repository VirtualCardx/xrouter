# xrouter

> 开源 AI API 网关 — 统一管理上游 AI 账号、分组、API Key 与调用额度

xrouter 把多个上游 AI 账号（如 Google AI Studio 的 Gemini API Key）统一接入一个后台，再通过平台生成的 API Key 对外提供调用。支持鉴权、账号分组、负载均衡、请求转发、额度统计等功能。

## 特性

- **多账号统一接入** — 将多个 Gemini、Z.AI/GLM 国际版 API Key 注册为上游账号，统一管理
- **分组管理** — 按分组组织上游账号，API Key 绑定分组实现灵活路由
- **负载均衡** — 请求在分组内的多个上游间随机分配，自动跳过不可用上游
- **自动重试** — 上游返回 429/5xx/401/403 时自动切换到其他上游重试
- **双重额度控制** — 上游账号和 API Key 均可设置每日请求限额
- **OpenAI 兼容** — 支持 `/v1/chat/completions` 等 OpenAI 格式接口，可直接对接现有工具，支持 Gemini 与 Z.AI/GLM 国际版上游
- **Gemini 原生透传** — 支持 `/v1beta/*` 原生 Gemini API 格式透传
- **流式响应** — 完整支持 SSE 流式输出
- **调用统计** — 记录每次调用的模型、状态、延迟、Token 用量
- **内置管理面板** — 开箱即用的 Web UI，无需额外前端部署
- **轻量部署** — 单二进制 + SQLite，无需外部依赖

## 快速开始

### 环境要求

- Rust 1.75+（编译）或直接使用 Docker

### 编译运行

```bash
# 克隆项目
git clone https://github.com/xrouter/xrouter.git
cd xrouter

# 编译
cargo build --release

# 运行（首次启动自动创建数据库并生成 admin token）
./target/release/xrouter
```

启动后控制台会打印 admin token，打开 `http://localhost:8000` 进入管理面板。

### Docker 运行

```bash
docker run -d \
  -p 8000:8000 \
  -v xrouter-data:/data \
  -e XROUTER_DATABASE_URL=sqlite:///data/xrouter.db?mode=rwc \
  -e XROUTER_ADMIN_TOKEN=your-secret-token \
  --name xrouter \
  xrouter:latest
```

### 配置项

通过环境变量配置：

| 变量 | 默认值 | 说明 |
|------|--------|------|
| `XROUTER_ADDR` | `0.0.0.0:8000` | 监听地址 |
| `XROUTER_DATABASE_URL` | `sqlite://xrouter.db?mode=rwc` | SQLite 连接串 |
| `XROUTER_ADMIN_TOKEN` | 自动生成 | 管理后台令牌 |
| `XROUTER_UPSTREAM_TIMEOUT_SECS` | `300` | 上游请求超时（秒） |
| `XROUTER_MAX_RETRIES` | `3` | 跨上游最大重试次数 |
| `RUST_LOG` | `xrouter=info,tower_http=info` | 日志级别 |

## 使用流程

### 1. 创建分组

在管理面板「分组」页创建分组，例如 `gemini-free`、`gemini-pro`。

### 2. 添加上游账号

在「上游」页选择上游类型并添加 API Key，指定所属分组。

- Gemini：默认 Base URL 为 `https://generativelanguage.googleapis.com`，可在 [Google AI Studio](https://aistudio.google.com/apikey) 获取 API Key。
- Z.AI/GLM 国际版：默认 Base URL 为 `https://api.z.ai/api/paas/v4`。如果使用 GLM Coding Plan，可改为 `https://api.z.ai/api/coding/paas/v4`。

### 3. 创建平台 API Key

在「API Key」页创建密钥，绑定一个或多个分组。系统会生成 `xr-xxxxxxxx` 格式的密钥。

### 4. 调用 API

使用平台密钥调用，支持两种格式：

**OpenAI 兼容格式**（推荐，兼容现有工具）：

```bash
curl http://localhost:8000/v1/chat/completions \
  -H "Authorization: Bearer xr-你的密钥" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gemini-2.0-flash",
    "messages": [{"role": "user", "content": "Hello!"}]
  }'
```

可直接对接任何支持 OpenAI API 的工具（如 ChatBox、Open WebUI、Cursor 等），将 API Base URL 设为 `http://localhost:8000/v1`，API Key 填入平台密钥即可。

**Gemini 原生格式**：

```bash
curl "http://localhost:8000/v1beta/models/gemini-2.0-flash:generateContent" \
  -H "Authorization: Bearer xr-你的密钥" \
  -H "Content-Type: application/json" \
  -d '{
    "contents": [{"parts": [{"text": "Hello!"}]}]
  }'
```

## API 接口

### 代理接口（使用平台 API Key）

| 方法 | 路径 | 说明 |
|------|------|------|
| `*` | `/v1/*` | OpenAI 兼容入口（Gemini 映射到 `/v1beta/openai/*`，Z.AI 直连 OpenAI 兼容路径） |
| `*` | `/v1beta/*` | Gemini 原生入口透传 |
| `GET` | `/health` | 健康检查 |

### 管理接口（使用 Admin Token）

| 方法 | 路径 | 说明 |
|------|------|------|
| `GET/POST` | `/admin/groups` | 列出/创建分组 |
| `PUT/DELETE` | `/admin/groups/:id` | 更新/删除分组 |
| `GET/POST` | `/admin/upstreams` | 列出/创建上游 |
| `PUT/DELETE` | `/admin/upstreams/:id` | 更新/删除上游 |
| `GET/POST` | `/admin/keys` | 列出/创建 API Key |
| `PUT/DELETE` | `/admin/keys/:id` | 更新/删除 API Key |
| `GET` | `/admin/stats` | 统计数据 |

## 项目结构

```
xrouter/
├── src/
│   ├── main.rs       # 入口：路由组装、服务启动
│   ├── config.rs     # 配置加载
│   ├── state.rs      # 全局共享状态
│   ├── error.rs      # 统一错误处理
│   ├── models.rs     # 数据模型
│   ├── db.rs         # 数据库查询
│   ├── auth.rs       # 鉴权中间件
│   ├── proxy.rs      # 代理转发核心
│   ├── admin.rs      # 管理 API
│   └── ui.rs         # 内置面板入口
├── static/
│   └── index.html    # 管理面板单页应用
├── migrations/
│   └── 0001_init.sql # 数据库初始化
├── Cargo.toml
└── Dockerfile
```

## 技术栈

- **Rust** + **Axum** — 高性能异步 Web 框架
- **SQLite** + **SQLx** — 嵌入式数据库，零外部依赖
- **Reqwest** — 上游 HTTP 调用
- **Tower HTTP** — 中间件（CORS、日志）

## License

MIT
