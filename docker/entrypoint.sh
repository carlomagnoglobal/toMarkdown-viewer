#!/bin/bash
set -e

# Virtual display settings
export DISPLAY=:99
XVFB_RESOLUTION="${XVFB_RESOLUTION:-1240x840x24}"

# With VNC_PASSWORD, both ways in ask for it. Without it, only the web page
# works, and whoever can reach port 6080 can use the app.
VNC_ACCESS=(-nopw -localhost -no6)
if [ -n "${VNC_PASSWORD:-}" ]; then
  VNC_AUTH="$(mktemp)"
  x11vnc -storepasswd "$VNC_PASSWORD" "$VNC_AUTH" > /dev/null 2>&1
  VNC_ACCESS=(-rfbauth "$VNC_AUTH")
  PASSWORD_LENGTH=${#VNC_PASSWORD}
fi
unset VNC_PASSWORD # the app does not need to see it

echo "Starting toMarkdown Viewer in Docker..."
echo "  Virtual display: $DISPLAY ($XVFB_RESOLUTION)"
echo "  Web interface: http://localhost:6080"
if [ -n "${VNC_AUTH:-}" ]; then
  echo "  VNC server: localhost:5900"
  echo "  Password: on"
  if [ "$PASSWORD_LENGTH" -gt 8 ]; then
    echo "  Note: VNC only uses the first 8 characters of the password."
  fi
else
  echo "  VNC server: off (set VNC_PASSWORD to use it)"
  echo "  Password: off. Publish the port only to this computer: -p 127.0.0.1:6080:6080"
fi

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

# Start x11vnc (VNC server) in the background on port 5900
# Use -forever so it keeps accepting connections
x11vnc -display $DISPLAY -forever "${VNC_ACCESS[@]}" -rfbport 5900 &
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
