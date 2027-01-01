FROM debian:bookworm-slim

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
    xvfb \
    xfce4 \
    xfce4-terminal \
    dbus-x11 \
    x11vnc \
    novnc \
    websockify \
    xdotool \
    scrot \
    chromium \
    python3 \
    ca-certificates \
    fonts-dejavu-core \
  && rm -rf /var/lib/apt/lists/*

RUN groupadd -g 1000 wisk \
  && useradd -m -u 1000 -g 1000 -s /bin/bash wisk \
  && mkdir -p /work /home/wisk/.config \
  && chown -R 1000:1000 /work /home/wisk

RUN printf '%s\n' \
  '#!/bin/sh' \
  'set -eu' \
  'if [ -z "${WISK_VNC_PASSWORD:-}" ]; then' \
  '  echo "WISK_VNC_PASSWORD is required" >&2' \
  '  exit 1' \
  'fi' \
  'rm -f /tmp/.X99-lock /tmp/vncpass' \
  'umask 077' \
  'x11vnc -storepasswd "$WISK_VNC_PASSWORD" /tmp/vncpass >/dev/null 2>&1' \
  'unset WISK_VNC_PASSWORD' \
  'export DISPLAY=:99' \
  'export HOME=/home/wisk' \
  'Xvfb :99 -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &' \
  'i=0' \
  'while [ "$i" -lt 40 ]; do' \
  '  if xdotool getdisplaygeometry >/dev/null 2>&1; then break; fi' \
  '  i=$((i + 1))' \
  '  sleep 0.25' \
  'done' \
  'dbus-run-session -- startxfce4 >/dev/null 2>&1 &' \
  'x11vnc -display :99 -localhost -rfbport 5900 -rfbauth /tmp/vncpass -forever -shared -noxdamage -quiet >/dev/null 2>&1 &' \
  'exec websockify --web=/usr/share/novnc 0.0.0.0:6080 127.0.0.1:5900' \
  > /usr/local/bin/start-desktop.sh \
  && chmod 755 /usr/local/bin/start-desktop.sh

USER 1000:1000
WORKDIR /work
ENV HOME=/home/wisk
ENV DISPLAY=:99

EXPOSE 6080
CMD ["/usr/local/bin/start-desktop.sh"]
