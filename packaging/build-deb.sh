#!/usr/bin/env bash
# Builds dist/intuigui_<version>_<architecture>.deb for the machine it runs on.
# Build on Debian 12, the oldest system it should run on (the C library decides).
# Needs `cargo install --locked cargo-deb` and `cargo install --locked cargo-about --features cli`,
# and trunk 0.21 with the wasm32-unknown-unknown target unless the viewer's page is built already.
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ "${GITHUB_REF:-}" == refs/tags/v* ]]; then
  version="${GITHUB_REF_NAME#v}"
else
  # Sorts before the first release and by date (deb-version(7)).
  version="0.0.0+git$(git log -1 --format=%cd --date=format:%Y%m%d%H%M).$(git rev-parse --short=7 HEAD)"
fi
export INTUIGUI_VERSION="$version"

mkdir -p target/package dist
# The page for phones and browsers; the same for every processor, so CI builds it once.
if [[ ! -f crates/intuigui-viewer/dist/index.html ]]; then
  (cd crates/intuigui-viewer && trunk build --release --locked)
fi
# The licences of the crates require their texts in every copy.
cargo about generate --locked --fail -c about.toml --manifest-path crates/intuigui-app/Cargo.toml \
  packaging/about.hbs -o target/package/THIRD_PARTY_LICENSES.html
grep -q 'MIT License' target/package/THIRD_PARTY_LICENSES.html

cargo deb --locked -p intuigui-app --deb-version "$version" --output dist/
