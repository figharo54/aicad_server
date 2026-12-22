# ---------- Build stage ----------
FROM rust:bookworm AS builder

WORKDIR /app

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libssl-dev \
 && rm -rf /var/lib/apt/lists/*

# Копируем оригинальный Cargo.toml + Cargo.lock + crates.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

# Убираем desktop/src-tauri из workspace (не нужен для сборки server).
RUN sed -i '/"desktop\/src-tauri"/d' Cargo.toml

RUN cargo build --release -p aicad-server --features postgres

# ---------- Runtime stage ----------
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
 && rm -rf /var/lib/apt/lists/*

RUN useradd -r -u 1000 -s /bin/false appuser

WORKDIR /app

COPY --from=builder /app/target/release/aicad-server /app/aicad-server

RUN chown -R appuser:appuser /app
USER appuser

ENV RUST_LOG=info
EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -f http://localhost:8080/health || exit 1

ENTRYPOINT ["/app/aicad-server"]