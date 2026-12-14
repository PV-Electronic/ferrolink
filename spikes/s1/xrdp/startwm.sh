#!/bin/sh
# Minimal session. With XRDP_XEV=1 (see entrypoint.sh) xev logs every key and pointer event, so
# tests can check what arrived. Off by default: the log records everything that is typed.
if [ -e /etc/xrdp/xev-enabled ]; then
  xev -geometry 4096x4096+0+0 > "$HOME/xev.log" 2>&1 &
fi
# Colored, so screenshots show wrong channel order or color depth.
exec xterm -bg '#c04020' -fg '#20ff40' -geometry 80x24+40+40
