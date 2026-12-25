#!/bin/sh
# The viewer for phones and browsers must have no way to a machine (roadmap 8.1, issue
# #138): neither its page nor the server behind it may be built with the controller
# interface, a controller backend or the operator's screen. Run from the workspace root.
set -eu
for crate in intuigui-viewer intuigui-bridge; do
  for target in wasm32-unknown-unknown x86_64-unknown-linux-gnu; do
    tree=$(cargo tree --locked -p "$crate" --target "$target" -e normal --prefix none)
    if echo "$tree" | grep -E '^intuigui-(controller|backend-[a-z]+|app|core) '; then
      echo "$crate ($target) must not depend on the above" >&2
      exit 1
    fi
  done
done
# The protocol names the commands; nothing here may use them.
if grep -rnE '\b(Command|Envelope|Controller)\b' crates/intuigui-viewer/src crates/intuigui-bridge/src \
  | grep -vE ':[0-9]+: *//'; then
  echo "the viewer must not know commands" >&2
  exit 1
fi
echo "The viewer is read-only."
