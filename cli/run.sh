#!/usr/bin/env sh
# Starts x sniper on macOS / Linux.
cd "$(dirname "$0")" || exit 1
for py in python3 python; do
  if command -v "$py" >/dev/null 2>&1; then exec "$py" x_sniper.py "$@"; fi
done
echo "x sniper needs Python 3.9 or newer."
echo "macOS: brew install python   ·   Debian/Ubuntu: sudo apt install python3"
exit 1
