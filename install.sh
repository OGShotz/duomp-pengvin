#!/usr/bin/env bash
# Installs Duomp for Pengvin, or updates it:
#   curl -fsSL https://raw.githubusercontent.com/OGShotz/duomp-pengvin/pengvin/install.sh | bash
# Another mods folder:   ... | bash -s -- /path/to/mods
# Take it off again:     ... | bash -s -- --remove
# It asks for no password and changes nothing outside your own folders.
set -euo pipefail

TAG=v0.4.8-r17.1
FILE=duomp-pengvin-0.4.8-17.1.tar.gz
SUM=770a9856a0f9ec886767419a878d95b972f0b286e9d63f0c93234da698e6e38d
FROM=${DUOMP_FROM:-https://github.com/OGShotz/duomp-pengvin/releases/download/$TAG}

say() { printf '%s\n' "$*"; }
stop() { printf '\nNot installed: %s\n' "$*" >&2; exit 1; }

# A folder of Pengvin's: the variable if it holds a whole path, else the usual place.
place() { case ${1:-} in /*) printf '%s' "$1/PengVIn" ;; *) printf '%s' "$HOME/$2/PengVIn" ;; esac; }

# Every value of one setting in Pengvin's config.toml, as "section<TAB>value".
setting() { # section key
  [ -f "$config" ] || return 0
  awk -v section="$1" -v key="$2" '
    /^[ \t]*\[/ { s = $0; sub(/^[ \t]*\[+[ \t]*/, "", s); sub(/[ \t]*\].*$/, "", s); next }
    /^[ \t]*[A-Za-z_"]/ {
      at = index($0, "="); if (!at) next
      k = substr($0, 1, at - 1); v = substr($0, at + 1)
      gsub(/[ \t"]/, "", k); sub(/^[ \t]*/, "", v)
      full = (s == "" ? k : s "." k); want = section "." key
      if (full != want && substr(full, length(full) - length(want)) != "." want) next
      q = substr(v, 1, 1); if (q != "\"" && q != "\047") next
      v = substr(v, 2); end = index(v, q); if (!end) next
      print (full == want ? "" : full) "\t" substr(v, 1, end - 1)
    }' "$config"
}
whole() { case $1 in "~/"*) printf '%s' "$HOME/${1#\~/}" ;; *) printf '%s' "$1" ;; esac; }

# Switches the mod on or off as the Mods page does, and leaves everything else in the file as it is.
switch() { # state.toml true|false
  local new; new=$(mktemp "$1.XXXXXX")
  awk -v on="$2" '
    function put() { if (!done) { print "duomp = " on; done = 1 } }
    /^[ \t]*\[/ { if (inside) put(); inside = ($0 ~ /^[ \t]*\[[ \t]*enabled[ \t]*\]/); if (inside) seen = 1 }
    inside && /^[ \t]*"?duomp"?[ \t]*=/ { put(); next }
    { print }
    END { if (inside) put(); if (!seen) { print "[enabled]"; put() } }' "$1" > "$new"
  mv -f "$new" "$1"
}

named_saves() { # the folder told to Duomp itself, if any
  local f=$mods/.pengvin/data/duomp/saves-folder.txt from
  [ ! -f "$f" ] || { IFS= read -r from < "$f" || true; whole "$from"; echo; }
}

# Whether the newest story in one of the saves folders came from a friend.
friends_story() {
  local from
  while IFS= read -r from; do
    case $from in /*) compgen -G "${from//[\[\]?*\\]/?}/7952987A/saves/*-friends-story.txt" > /dev/null && return 0 ;; esac
  done < <(printf '%s\n' "$data/saves" "$data"/profiles/*/saves; setting paths saves | cut -f2 | while IFS= read -r from; do whole "$from"; echo; done; named_saves)
  return 1
}

in_use() { # whether a running game has it loaded
  local m; for m in /proc/[0-9]*/maps; do
    if grep -qsF '/duomp/libduomp.so' "$m" 2>/dev/null; then return 0; fi
  done; return 1
}

main() {
  [ "$(uname -s)" = Linux ] || stop "this one is for Linux. On Windows use the original: https://github.com/Brody987/duomp"
  [ "$(uname -m)" = x86_64 ] || stop "this needs a 64-bit Intel or AMD processor."
  [ "$(id -u)" != 0 ] || stop "run it as yourself, without sudo."
  local t; for t in tar sha256sum awk grep mktemp; do command -v "$t" > /dev/null || stop "the program $t is missing."; done

  local data config mods="" remove="" anyway=""
  data=$(place "${XDG_DATA_HOME:-}" .local/share)
  config=$(place "${XDG_CONFIG_HOME:-}" .config)/config.toml
  while [ $# -gt 0 ]; do
    case $1 in
      --remove) remove=1 ;;
      --anyway) anyway=1 ;;
      -*) stop "I don't know $1." ;;
      *) mods=$(whole "$1"); case $mods in /*) ;; *) mods=$PWD/$mods ;; esac ;;
    esac
    shift
  done

  if [ -z "$mods" ]; then
    mods=$(setting title mods | awk -F '\t' '$1 == "" { v = $2 } END { print v }')
    if [ -n "$mods" ]; then
      mods=$(whole "$mods")
    else
      [ -d "$data" ] || [ -f "$config" ] || stop "I can't find Pengvin here. Start it once and try again, or name your mods folder:
  curl -fsSL https://raw.githubusercontent.com/OGShotz/duomp-pengvin/pengvin/install.sh | bash -s -- /path/to/mods"
      mods=$data/mods
    fi
  fi
  case $mods in /*) ;; *) stop "the mods folder in $config isn't a whole path: $mods" ;; esac
  local state=$mods/.pengvin/state.toml
  in_use && stop "the game is running with Duomp. Close it and try again."

  if [ -n "$remove" ]; then
    [ -f "$mods/duomp/mod.toml" ] || stop "Duomp isn't in $mods, so there is nothing to remove."
    if [ -z "$anyway" ] && friends_story; then
      stop "you still have a friend's story in your saves, and Duomp is what puts your own back. Start the game, press F6, choose \"Put my own saves back\", close the game, start it once more, and run this again after that.
To remove it all the same: ... | bash -s -- --remove --anyway (your own saves are in the folder saves-backup-duomp-own-... beside the others)"
    fi
    rm -rf -- "$mods/duomp"
    # What it was still to do at the next start.
    rm -f -- "$mods/.pengvin/data/duomp/"{saves-job.bin,saves-job.new,host-save-planned.txt,rejoin-host.txt}
    [ ! -f "$state" ] || switch "$state" false
    say "Duomp is removed from $mods. Your saves and Duomp's settings are still there."
    return
  fi

  local glibc; glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{ print $2 }') || true
  if [ -n "$glibc" ] && [ "$(printf '%s\n' 2.35 "$glibc" | sort -V | head -1)" != 2.35 ]; then
    stop "your Linux is too old (glibc $glibc, it needs 2.35)."
  fi

  temp=$(mktemp -d)
  trap 'rm -rf -- "$temp"' EXIT
  say "Getting Duomp 0.4.8 for Pengvin..."
  if command -v curl > /dev/null; then
    curl -fsSL --retry 3 -o "$temp/$FILE" "$FROM/$FILE" || stop "the download failed. Check your internet and try again."
  elif command -v wget > /dev/null; then
    wget -q -O "$temp/$FILE" "$FROM/$FILE" || stop "the download failed. Check your internet and try again."
  else
    stop "it needs curl or wget."
  fi
  printf '%s  %s\n' "$SUM" "$temp/$FILE" | sha256sum -c --status - || stop "the download is damaged. Try again."

  # A copy of the saves first.
  local kept="" from n=0 list
  list=$( { printf '%s\n' "$data/saves"; for from in "$data"/profiles/*/saves; do printf '%s\n' "$from"; done
            setting paths saves | cut -f2 | while IFS= read -r from; do whole "$from"; echo; done; named_saves; } | sort -u)
  while IFS= read -r from; do
    case $from in /*) ;; *) continue ;; esac
    [ -d "$from" ] && [ -n "$(ls -A -- "$from")" ] || continue
    if [ -z "$kept" ]; then
      kept=$HOME/pengvin-saves-$(date +%Y%m%d-%H%M%S)
      mkdir -- "$kept" || stop "I couldn't make a folder for a copy of your saves."
    fi
    n=$((n + 1))
    mkdir -- "$kept/$n" && cp -aH -- "$from" "$kept/$n/" && printf '%s\n' "$from" > "$kept/$n/where-from.txt" || stop "I couldn't copy your saves from $from."
  done <<< "$list"

  # Whole and beside its place first, so that a half one is never there.
  mkdir -p -- "$mods/.pengvin" || stop "I can't write in $mods."
  new=$(mktemp -d "$mods/.duomp-XXXXXX")
  trap 'rm -rf -- "$temp" "$new"' EXIT
  tar -xzf "$temp/$FILE" -C "$new" || stop "unpacking failed. Is the disk full?"
  [ -f "$new/duomp/mod.toml" ] && [ -f "$new/duomp/libduomp.so" ] && [ -x "$new/duomp/duomp-net" ] || stop "the download isn't what it should be."
  if [ -e "$mods/duomp" ]; then
    [ -f "$mods/duomp/mod.toml" ] || stop "$mods/duomp is there already and isn't Duomp. Move it away first."
    mv -- "$mods/duomp" "$new/old"
  fi
  if ! mv -- "$new/duomp" "$mods/duomp"; then
    [ ! -e "$new/old" ] || mv -- "$new/old" "$mods/duomp"
    stop "I couldn't put it in $mods."
  fi

  # Pengvin takes over the mods of its older versions as long as there's no state.toml: with others there, it stays so.
  local others on=1
  others=$(find "$mods" -mindepth 1 -maxdepth 1 ! -name '.*' ! -name duomp -print -quit)
  if [ -f "$state" ]; then
    switch "$state" true
  elif [ -z "$others" ]; then
    printf '[enabled]\nduomp = true\n' > "$state"
  else
    on=""
  fi

  say ""
  say "Duomp is installed in $mods"
  [ -z "$kept" ] || say "A copy of your saves is in $kept"
  if [ -n "$on" ]; then
    say "It is switched on. Start the game, load your save and press F6."
  else
    say "Now open the Pengvin Launcher, go to Mods and switch Duomp on. Then start the game, load your save and press F6."
  fi
  say "For the newest things everyone needs Duomp 0.4.8."
  if ! command -v wl-copy > /dev/null && ! command -v xclip > /dev/null; then
    say "To copy join codes, install wl-clipboard (or xclip on X11). Without it, use my-code.txt and friend-code.txt, see the readme."
  fi
  if setting title mods | awk -F '\t' '$1 != "" { found = 1 } END { exit !found }'; then
    say "Some of your Pengvin profiles have a mods folder of their own. For those, run this again with that folder at the end."
  fi
}

temp="" new=""
main "$@"
