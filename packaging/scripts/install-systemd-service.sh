#!/bin/bash
# SPDX-License-Identifier: MulanPSL-2.0

set -e

# This script only installs the systemd unit file. It does not install the
# scx-supervisord binary, configuration files, or any scheduler policy binaries.
echo "Installing scx-supervisord systemd service unit file..."

PROJECT_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"

sudo cp "$PROJECT_ROOT/service/scx-supervisord.service" /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl disable scx-supervisord.service || true

echo "scx-supervisord systemd service installed successfully."
echo "Service is disabled by default. To start it, run:"
echo "  sudo systemctl start scx-supervisord"
echo "To enable it to start at boot, run:"
echo "  sudo systemctl enable scx-supervisord"
