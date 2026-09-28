#!/bin/bash
set -e

# Virtual display settings
export DISPLAY=:99
XVFB_RESOLUTION="${XVFB_RESOLUTION:-1240x840x24}"

echo "Starting toMarkdown Viewer in Docker..."
echo "  Virtual display: $DISPLAY ($XVFB_RESOLUTION)"
echo "  Web interface: http://localhost:6080"
echo "  VNC server: localhost:5900"

# Start Xvfb (virtual framebuffer X server) in the background
Xvfb $DISPLAY -screen 0 $XVFB_RESOLUTION &
XVFB_PID=$!
sleep 2  # Give Xvfb time to start

# Start a minimal window manager (fluxbox) in the background
fluxbox &
WM_PID=$!
sleep 1

# Start the toMarkdown Viewer app in the background
to_markdown_gui &
APP_PID=$!
sleep 2

# Start x11vnc (VNC server) in the background, listening on 5900
# Use -forever so it keeps accepting connections
x11vnc -display $DISPLAY -forever -nopw -listen localhost -rfbport 5900 &
VNC_PID=$!
sleep 1

# Start noVNC (web-based VNC client) via websockify
# Serves on port 6080, proxies to VNC on localhost:5900
mkdir -p /tmp/novnc
cd /tmp/novnc
websockify --web=/usr/share/novnc/ 6080 localhost:5900 &
NOVNC_PID=$!

echo ""
echo "toMarkdown Viewer is running."
echo "Open http://localhost:6080 in your browser to use the app."
echo ""

# Keep the container alive; forward signals to child processes
trap "kill $XVFB_PID $WM_PID $APP_PID $VNC_PID $NOVNC_PID 2>/dev/null; exit 0" SIGTERM SIGINT

wait
