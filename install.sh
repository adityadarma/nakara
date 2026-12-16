#!/usr/bin/env bash
# Installs the `nakara` CLI from the latest GitHub release.
#
#   ./install.sh
#   curl -fsSL https://github.com/adityadarma/nakara/releases/latest/download/install.sh | bash
#
# Environment:
#   NAKARA_VERSION       CLI version to install, for example 0.1.0 (default: latest)
#   NAKARA_INSTALL_DIR   directory for the binary (default: ${CARGO_HOME:-$HOME/.cargo}/bin)
#   NAKARA_REPO          GitHub repository as owner/name
#   NAKARA_DOWNLOAD_URL  base URL of the releases (default: https://github.com/$NAKARA_REPO/releases)

set -euo pipefail

repo=${NAKARA_REPO:-adityadarma/nakara}
version=${NAKARA_VERSION:-latest}
# Accepts 0.1.0, v0.1.0, or cli-v0.1.0; CLI releases are tagged cli-v<version>.
if [ "$version" != latest ]; then
  version=${version#cli-}
  version=cli-v${version#v}
fi
base=${NAKARA_DOWNLOAD_URL:-https://github.com/$repo/releases}
install_dir=${NAKARA_INSTALL_DIR:-${CARGO_HOME:-$HOME/.cargo}/bin}

fail() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

detect_target() {
  local os arch
  os=$(uname -s)
  arch=$(uname -m)
  case "$os" in
    Linux) os=linux ;;
    Darwin)
      os=macos
      # A shell running under Rosetta reports x86_64 on Apple Silicon.
      if [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
        arch=arm64
      fi
      ;;
    MINGW* | MSYS* | CYGWIN*) os=windows ;;
    *) fail "unsupported operating system: $os" ;;
  esac
  case "$arch" in
    x86_64 | amd64) arch=x86_64 ;;
    arm64 | aarch64) arch=aarch64 ;;
    *) fail "unsupported CPU architecture: $arch" ;;
  esac
  case "$os-$arch" in
    linux-x86_64) echo x86_64-unknown-linux-musl ;;
    linux-aarch64) echo aarch64-unknown-linux-musl ;;
    macos-x86_64) echo x86_64-apple-darwin ;;
    macos-aarch64) echo aarch64-apple-darwin ;;
    windows-x86_64) echo x86_64-pc-windows-msvc ;;
    *) fail "no prebuilt nakara for $os on $arch" ;;
  esac
}

download() {
  local url=$1 destination=$2
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 -o "$destination" "$url" || fail "could not download $url"
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "$destination" "$url" || fail "could not download $url"
  else
    fail "curl or wget is required"
  fi
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d' ' -f1
  else
    fail "sha256sum or shasum is required to verify the download"
  fi
}

target=$(detect_target)
asset=nakara-$target.tar.gz
binary=nakara
case "$target" in *windows*) binary=nakara.exe ;; esac

if [ "$version" = latest ]; then
  url_base=$base/latest/download
else
  url_base=$base/download/$version
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "Downloading $asset ($version)"
download "$url_base/$asset" "$tmp/$asset"
download "$url_base/$asset.sha256" "$tmp/$asset.sha256"

expected=$(cut -d' ' -f1 <"$tmp/$asset.sha256")
actual=$(sha256_of "$tmp/$asset")
[ -n "$expected" ] && [ "$expected" = "$actual" ] || fail "checksum mismatch for $asset; nothing was installed"

tar -xzf "$tmp/$asset" -C "$tmp"
[ -f "$tmp/$binary" ] || fail "$asset does not contain $binary"

mkdir -p "$install_dir"
cp "$tmp/$binary" "$install_dir/.$binary.new"
chmod 755 "$install_dir/.$binary.new"
mv -f "$install_dir/.$binary.new" "$install_dir/$binary"

echo "Installed $("$install_dir/$binary" --version) to $install_dir/$binary"
case ":$PATH:" in
  *":$install_dir:"*) ;;
  *) echo "note: $install_dir is not in your PATH; add it to your shell profile to run \`nakara\`." ;;
esac
