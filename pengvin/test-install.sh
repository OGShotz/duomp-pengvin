#!/usr/bin/env bash
# Tries install.sh in made-up homes. Needs the internet: it installs the real release.
set -uo pipefail
script=$(realpath "$(dirname "$0")/../install.sh")
room=$(mktemp -d); trap 'rm -rf "$room"' EXIT
unset XDG_DATA_HOME XDG_CONFIG_HOME
bad=0
ok() { if eval "$2"; then echo "ok    $1"; else echo "WRONG $1"; sed 's/^/      /' "$out"; bad=1; fi; }
home() { export HOME="$room/$1 home"; out=$room/$1.txt; data=$HOME/.local/share/PengVIn; conf=$HOME/.config/PengVIn; mkdir -p "$HOME"; cd "$HOME" || exit 1; }
run() { bash -s -- "$@" < "$script" > "$out" 2>&1; }
put() { mkdir -p "$(dirname "$1")"; printf '%b' "$2" > "$1"; }

home none
ok "without Pengvin it stops" '! run && grep -q "find Pengvin" "$out" && [ -z "$(ls -A "$HOME")" ]'

home plain; put "$data/saves/7952987A/saves/one" save; put "$data/profiles/two/saves/x" other
ok "fresh" run
ok "  the mod is there" '[ -f "$data/mods/duomp/mod.toml" ] && [ -x "$data/mods/duomp/duomp-net" ] && [ -f "$data/mods/duomp/libduomp.so" ]'
ok "  it is on" '[ "$(cat "$data/mods/.pengvin/state.toml")" = "$(printf "[enabled]\nduomp = true")" ]'
ok "  both saves are copied" '[ "$(cat "$HOME"/pengvin-saves-*/*/saves/7952987A/saves/one)" = save ] && [ "$(cat "$HOME"/pengvin-saves-*/*/saves/x)" = other ]'
ok "  nothing is left over" '[ -z "$(find "$data/mods" -name ".duomp-*")" ]'
ok "  the network program starts" '"$data/mods/duomp/duomp-net" < /dev/null > /dev/null 2>&1; [ $? -lt 126 ]'
ok "  the mod can be loaded" '! ldd "$data/mods/duomp/libduomp.so" | grep -q "not found"'
ok "  the voice program is there" '[ -x "$data/mods/duomp/duomp-voice" ]'
echo mine > "$data/mods/duomp/extra"; printf '[enabled]\nalpha = true\n"duomp" = false\nzeta = false\n' > "$data/mods/.pengvin/state.toml"; put "$data/mods/.pengvin/data/duomp/online.ini" keep
sleep 1
ok "again, as an update" 'run && [ ! -e "$data/mods/duomp/extra" ] && [ -f "$data/mods/duomp/mod.toml" ]'
ok "  only its own switch changes" '[ "$(cat "$data/mods/.pengvin/state.toml")" = "$(printf "[enabled]\nalpha = true\nduomp = true\nzeta = false")" ]'
ok "  its settings stay" '[ "$(cat "$data/mods/.pengvin/data/duomp/online.ini")" = keep ]'
sleep 300 3< "$data/mods/duomp/libduomp.so" & s=$!
if command -v python3 > /dev/null; then
  python3 -c 'import mmap,sys,time; f=open(sys.argv[1],"rb"); m=mmap.mmap(f.fileno(),0,access=mmap.ACCESS_READ); print("up",flush=True); time.sleep(60)' "$data/mods/duomp/libduomp.so" > "$room/up" & p=$!
  while [ ! -s "$room/up" ]; do sleep 0.1; done
  ok "not while the game has it open" '! run && grep -q "game is running" "$out"'
  kill $p
  wait $p 2> /dev/null
fi
kill $s
ok "removing" 'run --remove && [ ! -e "$data/mods/duomp" ] && grep -q "duomp = false" "$data/mods/.pengvin/state.toml" && [ -f "$data/saves/7952987A/saves/one" ]'
ok "removing twice stops" '! run --remove'

home named; put "$conf/config.toml" '# mods = "/no"\n[display]\nmods = "/wrong"\n[title]\nmods = "~/my mods" # here\n[paths]\nsaves = \047~/my saves\047\n[profile.x.title]\nmods = "/else"\n'
put "$HOME/my saves/a" b; put "$HOME/my mods/other/mod.toml" x
ok "the folder in the settings" 'run && [ -f "$HOME/my mods/duomp/mod.toml" ] && [ ! -e "$data" ]'
ok "  the named saves are copied" '[ "$(cat "$HOME"/pengvin-saves-*/1/"my saves"/a)" = b ]'
ok "  with other mods and no list it leaves the switch" '[ ! -e "$HOME/my mods/.pengvin/state.toml" ] && grep -q "switch Duomp on" "$out"'
ok "  it speaks of the other profile" 'grep -q "profiles have a mods folder" "$out"'

home dotted; put "$conf/config.toml" 'title.mods = "'"$HOME"'/m"\n'; put "$HOME/m/.pengvin/state.toml" '[enabled]\nb = true\n\n[more]\nduomp = 1\n'
ok "dotted settings" 'run && [ -f "$HOME/m/duomp/mod.toml" ]'
ok "  a list without it" 'grep -A3 "enabled" "$HOME/m/.pengvin/state.toml" | grep -q "duomp = true" && grep -A1 more "$HOME/m/.pengvin/state.toml" | grep -q "duomp = 1"'

home given; mkdir -p here
ok "a folder that is named, not whole" 'run here && [ -f "$HOME/here/duomp/mod.toml" ]'

home stranger; put "$data/mods/duomp/notes" mine
ok "somebody else's folder is left alone" '! run && [ "$(cat "$data/mods/duomp/notes")" = mine ] && [ -z "$(find "$data/mods" -name ".duomp-*")" ]'

home broken; mkdir -p "$data" "$room/wrong"; echo nonsense > "$room/wrong/duomp-pengvin-0.4.8-15.5.tar.gz"
if command -v curl > /dev/null; then ok "a damaged download" '! DUOMP_FROM="file://$room/wrong" run && grep -q damaged "$out" && [ ! -e "$data/mods" ]'; fi
ok "no download" '! DUOMP_FROM="http://127.0.0.1:9" run && grep -q "download failed" "$out" && [ ! -e "$data/mods" ]'
exit $bad
