#!/bin/sh
# install-release.sh accepts HTTPS, and plain HTTP only on loopback.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

INSTALL_RELEASE_SOURCE_ONLY=1 . "$ROOT/install-release.sh"

require_safe_url "https://github.com/jdurand/dotfiles/releases/download/mux-v0.1.0/SHA256SUMS"
require_safe_url "http://127.0.0.1:9/download"
require_safe_url "http://localhost/download"
require_safe_url "http://[::1]/download"

if (require_safe_url "http://example.com/download") 2>/dev/null; then
  echo "non-loopback http was accepted" >&2
  exit 1
fi
if (require_safe_url "http://user@127.0.0.1/download") 2>/dev/null; then
  echo "http URL with userinfo was accepted" >&2
  exit 1
fi

echo "install-release.sh URL tests passed"
