#!/usr/bin/env bash
# Update only3d end to end on macOS, against a fake release served from this computer:
#   tools/update_e2e.sh
# It packages target/release/only3d twice with packaging/macos/package.sh: as the installed app
# (this version, in a temporary folder, never /Applications) and as a release one patch newer,
# with a SHA256SUMS.txt and a GitHub-style release list on a local web server. Then:
#   1. `only3d update --check` finds the newer version and lists what changed;
#   2. an agent's `describe` carries the one-line notice;
#   3. a corrupted checksum is refused and the installed app is left as it was;
#   4. `only3d update` replaces the app with the new one.
# Build first: cargo build --release -p only3d
set -euo pipefail
[ "$(uname)" = Darwin ] || { echo "macOS only (the .dmg path)"; exit 2; }
root="$(cd "$(dirname "$0")/.." && pwd)"
bin="$root/target/release/only3d"
[ -x "$bin" ] || { echo "build first: cargo build --release -p only3d"; exit 2; }
cur="$("$bin" --version | awk '{print $2}')"
IFS=. read -r ma mi pa <<<"$cur"
new="$ma.$mi.$((pa + 1))"
work="$(mktemp -d)"
server=""
cleanup() {
  if [ -n "$server" ]; then kill "$server" 2>/dev/null; wait "$server" 2>/dev/null; fi || true
  hdiutil detach -quiet "$work/mnt" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
fail() { echo "FAIL: $*"; exit 1; }

echo "installed: $cur, release: $new, in $work"
# the installed app
"$root/packaging/macos/package.sh" "$bin" "$cur" "$work/old" >/dev/null 2>&1
mkdir -p "$work/mnt" "$work/apps"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/mnt" "$work/old/only3d-$cur-macos-universal.dmg"
ditto "$work/mnt/only3d.app" "$work/apps/only3d.app"
hdiutil detach -quiet "$work/mnt"
app="$work/apps/only3d.app"
plist_version() { /usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$app/Contents/Info.plist"; }
[ "$(plist_version)" = "$cur" ] || fail "the installed app isn't $cur"

# the release: the disk image, its checksum and a release list in GitHub's format
mkdir -p "$work/rel"
"$root/packaging/macos/package.sh" "$bin" "$new" "$work/rel" >/dev/null 2>&1
dmg="only3d-$new-macos-universal.dmg"
port=$((20000 + RANDOM % 20000))
url="http://127.0.0.1:$port"
cat >"$work/rel/releases.json" <<EOF
[{"tag_name": "v$new", "draft": false, "prerelease": true, "html_url": "$url/release",
  "body": "## What changed\n\n- **The update test release:** made by tools/update_e2e.sh.\n",
  "assets": [{"name": "$dmg", "browser_download_url": "$url/$dmg", "size": $(stat -f %z "$work/rel/$dmg")},
             {"name": "SHA256SUMS.txt", "browser_download_url": "$url/SHA256SUMS.txt", "size": 100}]}]
EOF
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$work/rel" >/dev/null 2>&1 &
server=$!
for _ in $(seq 50); do curl -fs "$url/releases.json" >/dev/null 2>&1 && break; sleep 0.1; done

export ONLY3D_HOME="$work/config" ONLY3D_SESSIONS="$work/sessions" ONLY3D_NO_WINDOW=1 ONLY3D_UPDATE_API="$url/releases.json"
run="$app/Contents/MacOS/only3d"

# 1. the check
out="$("$run" update --check)"
echo "$out" | grep -q "only3d $new is out" || fail "update --check: $out"
echo "$out" | grep -q "The update test release" || fail "no 'what changed' in: $out"
echo "ok: update --check finds $new"

# 2. an agent's describe carries the notice (from what the check remembered)
out="$("$run" call describe '{}')"
echo "$out" | grep -q "Update: only3d $new is out" || fail "describe has no update line"
echo "ok: describe tells the agent"

# 3. a corrupted checksum is refused, and the app stays
echo "0000000000000000000000000000000000000000000000000000000000000000  $dmg" >"$work/rel/SHA256SUMS.txt"
if out="$("$run" update 2>&1)"; then fail "installed despite a wrong checksum: $out"; fi
echo "$out" | grep -q "doesn't match its checksum" || fail "unexpected error: $out"
[ "$(plist_version)" = "$cur" ] || fail "the app changed after a refused update"
echo "ok: a wrong checksum is refused, the app is untouched"

# 4. the real thing
(cd "$work/rel" && shasum -a 256 "$dmg" >SHA256SUMS.txt)
out="$("$run" update 2>&1)" || fail "update: $out"
echo "$out" | grep -q "is installed in" || fail "unexpected: $out"
[ "$(plist_version)" = "$new" ] || fail "the app is still $(plist_version)"
codesign --verify --deep "$app" || fail "the new app's signature doesn't verify"
"$run" --version >/dev/null || fail "the new app doesn't run"
[ ! -e "$work/apps/.only3d-old.app" ] && [ ! -e "$work/apps/.only3d-update.app" ] || fail "leftovers next to the app"
grep -q "\"installed\": \"$new\"" "$work/config/update.json" || fail "the window wouldn't offer Restart"
echo "ok: update replaced the app with $new (signature verifies, it runs, Restart is offered)"
echo "PASS"
