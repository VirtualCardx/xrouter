# ── 构建阶段 ──
FROM rust:1.83-slim AS builder

WORKDIR /app

# 安装编译依赖
RUN apt-get update && apt-get install -y pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*

# 先复制 Cargo 文件利用 Docker 缓存
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY migrations/ migrations/
COPY static/ static/

# 编译 release 版本
RUN cargo build --release

# ── 运行阶段 ──
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y ca-certificates && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /app/target/release/xrouter /app/xrouter
COPY --from=builder /app/migrations /app/migrations
COPY --from=builder /app/static /app/static

ENV XROUTER_ADDR=0.0.0.0:8000
ENV XROUTER_DATABASE_URL=sqlite:///data/xrouter.db?mode=rwc

VOLUME /data

EXPOSE 8000

CMD ["/app/xrouter"]
