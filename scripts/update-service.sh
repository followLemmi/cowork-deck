#!/bin/sh
# Updates a cowork-deckd that runs as a service in ~/.local/lib/cowork-deck, for releases
# that cannot be updated from another machine yet (before 0.8). To be run on that machine:
#
#   curl -fsSL https://raw.githubusercontent.com/followLemmi/cowork-deck/main/scripts/update-service.sh | sh
#
# Agents that are at work at that moment are cut off. Their conversations stay.
set -eu
place="$HOME/.local/lib/cowork-deck"
latest="https://github.com/followLemmi/cowork-deck/releases/latest/download"
die() { echo "$*" >&2; exit 1; }

[ -x "$place/cowork-deckd" ] || die "There is no cowork-deckd in $place. An installed app is updated in its own window."
tmp="$(mktemp -d "$place/.next.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT

version="$(curl -fsSL "$latest/latest.json" | tr ',{}' '\n\n\n' | sed -n 's/^ *"version": *"v\{0,1\}\([0-9.]*\)".*/\1/p' | head -n 1)"
[ -n "$version" ] || die "The newest release could not be looked up."
echo "This is $("$place/cowork-deckd" --version). The newest is $version."

case "$(uname -s) $(uname -m)" in
  "Linux x86_64")
    curl -fL --progress-bar -o "$tmp/bundle" "$latest/cowork-deck_${version}_amd64.deb"
    # A .deb is an archive of archives: each member has 60 bytes before it that end in its size.
    at=8
    while :; do
      head="$(tail -c +$((at + 1)) "$tmp/bundle" | head -c 60)"
      [ -n "$head" ] || die "The download is not what it should be."
      name="$(printf '%s' "$head" | cut -c 1-16 | tr -d ' /')"
      size="$(printf '%s' "$head" | cut -c 49-58 | tr -d ' ')"
      [ "$name" = data.tar.gz ] && break
      at=$((at + 60 + size + size % 2))
    done
    tail -c +$((at + 61)) "$tmp/bundle" | head -c "$size" | tar -xzf - -C "$tmp"
    new="$tmp/usr/bin" ;;
  "Darwin arm64" | "Darwin x86_64")
    [ "$(uname -m)" = arm64 ] && kind=aarch64 || kind=x64
    curl -fL --progress-bar "$latest/cowork-deck_${version}_${kind}.app.tar.gz" | tar -xzf - -C "$tmp"
    new="$tmp/cowork-deck.app/Contents/MacOS" ;;
  *) die "There are no releases for this kind of machine." ;;
esac

# Before anything is replaced.
"$new/cowork-deckd" --version | grep -q " $version\$" || die "Version $version does not run on this machine."
for name in cowork_report cowork_memory cowork-deckd; do
  mv -f "$new/$name" "$place/$name"
done
echo "Version $version is in place. The service starts anew."
case "$(uname -s)" in
  Linux) systemctl --user restart --no-block cowork-deckd ;;
  Darwin) launchctl kickstart -k "gui/$(id -u)/dev.coworkdeck.deckd" ;;
esac
