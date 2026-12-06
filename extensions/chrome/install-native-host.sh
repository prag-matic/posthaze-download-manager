#!/usr/bin/env bash
set -euo pipefail

DEFAULT_ID="eiophahfcjidkfgdddgejjglglaopahi"
EXTENSION_ID="${1:-$DEFAULT_ID}"
PROFILE="${2:-debug}"

TRIMMED_ID="${EXTENSION_ID#chrome-extension://}"
TRIMMED_ID="${TRIMMED_ID%/}"
if [[ ! "$TRIMMED_ID" =~ ^[a-p]{32}$ ]]; then
    echo "ExtensionId must be 32 lowercase letters (a-p). Got: '$EXTENSION_ID'" >&2
    exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
HOST_EXE="$REPO_ROOT/target/$PROFILE/posthaze-cli"

if [[ ! -x "$HOST_EXE" ]]; then
    if command -v posthaze-cli >/dev/null 2>&1; then
        HOST_EXE="$(command -v posthaze-cli)"
    else
        echo "Host binary not found at $HOST_EXE. Build it first with: cargo build -p posthaze-cli" >&2
        exit 1
    fi
fi

if [[ "$TRIMMED_ID" == "$DEFAULT_ID" ]]; then
    ORIGINS="\"chrome-extension://$TRIMMED_ID/\""
else
    ORIGINS="\"chrome-extension://$TRIMMED_ID/\", \"chrome-extension://$DEFAULT_ID/\""
fi

MANIFEST_JSON=$(cat <<EOF
{
  "name": "com.posthaze.host",
  "description": "Posthaze Download Manager Native Messaging Host",
  "path": "$HOST_EXE",
  "type": "stdio",
  "allowed_origins": [$ORIGINS]
}
EOF
)

CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
for browser_dir in "google-chrome" "chromium" "microsoft-edge" "BraveSoftware/Brave-Browser"; do
    hosts_dir="$CONFIG_HOME/$browser_dir/NativeMessagingHosts"
    mkdir -p "$hosts_dir"
    printf '%s\n' "$MANIFEST_JSON" > "$hosts_dir/com.posthaze.host.json"
done

for sandbox_root in \
    "$HOME/snap/chromium/common/chromium" \
    "$HOME/.var/app/com.google.Chrome/config/google-chrome" \
    "$HOME/.var/app/org.chromium.Chromium/config/chromium" \
    "$HOME/.var/app/com.microsoft.Edge/config/microsoft-edge" \
    "$HOME/.var/app/com.brave.Browser/config/BraveSoftware/Brave-Browser"; do
    if [[ -d "$sandbox_root" ]]; then
        hosts_dir="$sandbox_root/NativeMessagingHosts"
        mkdir -p "$hosts_dir"
        printf '%s\n' "$MANIFEST_JSON" > "$hosts_dir/com.posthaze.host.json"
    fi
done

echo "Registered com.posthaze.host -> $HOST_EXE (Extension ID: $TRIMMED_ID)"
