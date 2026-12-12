#!/bin/sh
# Install the ultrallm gateway binary from GitHub Releases.
#
#   curl -fsSL https://raw.githubusercontent.com/goodput-dev/ultrallm/main/install.sh | sh
#
# Environment variables:
#   ULTRALLM_VERSION   Release tag to install, e.g. v0.1.0 (default: the latest release)
#   INSTALL_DIR        Where to put the binary (default: ~/.local/bin)
#   ULTRALLM_LIBC      Linux only: "musl" (default; static, no system libraries needed, no
#                      local ONNX embeddings) or "gnu" (the full default build; v0.1.0's
#                      gnu build also needs libxmlsec1-openssl at runtime)
#   ULTRALLM_DOWNLOAD_URL  Base URL holding the release archives (default: the GitHub
#                      release for the tag). For mirrors and testing.
#
# Detects the OS and CPU, downloads the matching archive, checks its SHA-256 against the
# published .sha256 file and installs the binary. Nothing else is changed.
set -eu

REPO="goodput-dev/ultrallm"
BIN="ultrallm"

say() { printf '%s\n' "$*" >&2; }
die() { say "error: $*"; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "'$1' is required but was not found"; }

download() {
  # download URL DEST. HTTPS only, unless ULTRALLM_DOWNLOAD_URL points elsewhere.
  if command -v curl >/dev/null 2>&1; then
    if [ -n "${ULTRALLM_DOWNLOAD_URL:-}" ]; then
      curl -fsSL "$1" -o "$2"
    else
      curl --proto '=https' --tlsv1.2 -fsSL "$1" -o "$2"
    fi
  elif command -v wget >/dev/null 2>&1; then
    if [ -n "${ULTRALLM_DOWNLOAD_URL:-}" ]; then
      wget -q -O "$2" "$1"
    else
      wget -q --https-only -O "$2" "$1"
    fi
  else
    die "curl or wget is required"
  fi
}

latest_tag() {
  url="https://github.com/$REPO/releases/latest"
  if command -v curl >/dev/null 2>&1; then
    final=$(curl --proto '=https' --tlsv1.2 -fsSLI -o /dev/null -w '%{url_effective}' "$url")
  else
    final=$(wget -q --https-only --max-redirect=5 -S -O /dev/null "$url" 2>&1 \
      | awk '/^  Location: /{loc=$2} END{print loc}')
  fi
  tag=${final##*/}
  case "$tag" in
    v*) printf '%s\n' "$tag" ;;
    *) die "could not determine the latest release (is there one yet?)" ;;
  esac
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    die "sha256sum or shasum is required to verify the download"
  fi
}

detect_target() {
  os=$(uname -s)
  arch=$(uname -m)
  case "$arch" in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=aarch64 ;;
    *) die "unsupported CPU architecture: $arch" ;;
  esac
  case "$os" in
    Linux)
      libc="${ULTRALLM_LIBC:-musl}"
      case "$libc" in
        musl | gnu) ;;
        *) die "ULTRALLM_LIBC must be 'musl' or 'gnu', not '$libc'" ;;
      esac
      printf '%s-unknown-linux-%s\n' "$arch" "$libc"
      ;;
    Darwin)
      # An x86_64 shell on Apple silicon (Rosetta) still gets the native build.
      if [ "$arch" = x86_64 ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ]; then
        arch=aarch64
      fi
      printf '%s-apple-darwin\n' "$arch"
      ;;
    *) die "unsupported OS: $os (build from source: cargo install --git https://github.com/$REPO ultrallm)" ;;
  esac
}

main() {
  need uname
  need tar
  need mktemp

  target=$(detect_target)
  tag="${ULTRALLM_VERSION:-}"
  if [ -z "$tag" ]; then
    tag=$(latest_tag)
  fi
  case "$tag" in v*) ;; *) tag="v$tag" ;; esac

  install_dir="${INSTALL_DIR:-$HOME/.local/bin}"
  asset="$BIN-$tag-$target.tar.gz"
  base="${ULTRALLM_DOWNLOAD_URL:-https://github.com/$REPO/releases/download/$tag}"

  tmp=$(mktemp -d 2>/dev/null || mktemp -d -t ultrallm)
  trap 'rm -rf "$tmp"' EXIT INT TERM

  say "Downloading $asset ($tag)"
  download "$base/$asset" "$tmp/$asset" || die "download failed: $base/$asset"
  download "$base/$asset.sha256" "$tmp/$asset.sha256" || die "download failed: $base/$asset.sha256"

  expected=$(awk '{print $1; exit}' "$tmp/$asset.sha256")
  actual=$(sha256_of "$tmp/$asset")
  [ -n "$expected" ] || die "empty checksum file"
  [ "$expected" = "$actual" ] || die "checksum mismatch for $asset (expected $expected, got $actual)"
  say "Checksum OK ($actual)"

  tar -xzf "$tmp/$asset" -C "$tmp"
  [ -f "$tmp/$BIN" ] || die "archive did not contain $BIN"

  mkdir -p "$install_dir"
  if command -v install >/dev/null 2>&1; then
    install -m 0755 "$tmp/$BIN" "$install_dir/$BIN"
  else
    cp "$tmp/$BIN" "$install_dir/$BIN"
    chmod 0755 "$install_dir/$BIN"
  fi
  say "Installed $install_dir/$BIN"

  case ":$PATH:" in
    *":$install_dir:"*) ;;
    *) say "Note: $install_dir is not on your PATH. Add it with: export PATH=\"$install_dir:\$PATH\"" ;;
  esac
  case "$target" in
    *-linux-gnu)
      if [ "$tag" = "v0.1.0" ]; then
        say "Note: the v0.1.0 gnu build needs libxmlsec1-openssl (Debian/Ubuntu: apt install libxmlsec1-openssl)."
      fi ;;
  esac
  "$install_dir/$BIN" --version >&2 || true
}

main "$@"
