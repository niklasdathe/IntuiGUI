#!/bin/sh
# Prints the "Rust dependencies" table of THIRD_PARTY_NOTICES.md from `cargo tree`:
# crates linked into the binaries ("built in"), used only while building ("build time"),
# or only by tests ("tests only"). Run from the workspace root.
set -eu
tree() {
  cargo tree --workspace --target all -e "$1" --prefix none --format '{p}|{l}|{r}' 2>/dev/null |
    sed 's/ (\*)//; s/ (proc-macro)//' | grep -v '^intuigui' | sort -u
}
tree normal > /tmp/tp-n
tree normal,build > /tmp/tp-nb
tree normal,build,dev > /tmp/tp-all
echo '| Crate | Licence | Repository | Use |'
echo '| --- | --- | --- | --- |'
awk -F'|' -v n=/tmp/tp-n -v nb=/tmp/tp-nb '
  BEGIN { while ((getline l < n) > 0) N[l]=1; while ((getline l < nb) > 0) B[l]=1 }
  { use = ($0 in N) ? "built in" : (($0 in B) ? "build time" : "tests only");
    split($1, c, " "); printf "| %s %s | %s | %s | %s |\n", c[1], c[2], $2, $3, use }
' /tmp/tp-all
