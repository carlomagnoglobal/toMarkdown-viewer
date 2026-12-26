# Multi-stage Dockerfile for toMarkdown Viewer
# Build stage: compile the Tauri GUI app for Linux
# Runtime stage: run it headless with Xvfb + VNC + noVNC for browser access

# ============================================================================
# Builder stage: compile the Rust/Tauri app
# ============================================================================
FROM rust:1.98-bookworm AS builder

WORKDIR /app

# Install Tauri Linux build dependencies (same as CI in release.yml)
RUN apt-get update && apt-get install -y --no-install-recommends \
    libwebkit2gtk-4.1-dev \
    libappindicator3-dev \
    librsvg2-dev \
    patchelf \
    libxdo-dev \
    libssl-dev \
    build-essential \
    file \
    wget \
    && rm -rf /var/lib/apt/lists/*

# Copy the entire source tree
COPY . .

# Build the app in release mode
RUN cargo build --release

# ============================================================================
# Runtime stage: Xvfb + window manager + VNC + noVNC
# ============================================================================
FROM debian:bookworm-slim

WORKDIR /app

# Install runtime libraries (non-dev versions of build deps) plus display stack
RUN apt-get update && apt-get install -y --no-install-recommends \
    libwebkit2gtk-4.1-0 \
    libappindicator3-1 \
    librsvg2-2 \
    libxdo3 \
    libssl3 \
    xvfb \
    fluxbox \
    x11vnc \
    novnc \
    websockify \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# Open the app at / instead of a list of files
RUN ln -s vnc.html /usr/share/novnc/index.html

# Copy the compiled binary from the builder stage
COPY --from=builder /app/target/release/to_markdown_gui /usr/local/bin/

# Copy the entrypoint script
COPY docker/entrypoint.sh /entrypoint.sh
RUN chmod +x /entrypoint.sh

# Expose ports:
# 6080 = noVNC web interface (browser access)
# 5900 = VNC server (for native VNC clients, only with VNC_PASSWORD set)
EXPOSE 6080 5900

ENTRYPOINT ["/entrypoint.sh"]
