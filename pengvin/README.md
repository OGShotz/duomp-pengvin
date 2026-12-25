# Duomp on Linux

Duomp as a native mod for [PengVIn](https://github.com/bit-twins/PengVIn-for-RDNA1) 0.3.0 or newer (mod interface 1.4). It plays with Duomp on Windows: same codes, same messages, same version of the link.

## Building it

On Linux with Rust, a C compiler and ALSA's development files (`libasound2-dev`, for the voice chat):

```sh
cargo build --release --lib --bin duomp-net
cargo build --release -p duomp-voice
```

`target/release/libduomp.so`, `target/release/duomp-net`, `target/release/duomp-voice` and `pengvin/package/mod.toml` go in one folder called `duomp` in PengVIn's mods folder.

## How it fits together

| | |
| --- | --- |
| `src/linux` | What ScriptHook VI does on Windows, on top of PengVIn's mod interface: the game's functions, keys, rounds, the clipboard, where the saves are |
| `src/bin/duomp-net.rs`, `src/wire.rs`, `src/linux/remote.rs` | PengVIn keeps the game off the internet. So `src/link.rs` runs in a small program of its own, which the mod starts through PengVIn and talks to over a pipe |
| `pengvin/voice`, `src/linux/voice.rs` | The voice chat's sound: a program of its own as well, so the mod loads on a system without ALSA's library. Without it only the voices are missing |
| `pengvin/win` | The few Windows calls the shared code makes, done the Linux way, so that code stays the same for both |
| `pengvin/c` | The same for the C files |
| `pengvin/natives.in` | The game's functions by number, from NativeDB (CC BY 4.0) |
| `pengvin/pengvin-mod` | PengVIn's own crate for mods, unchanged (GPL-3.0-or-later) |

It doesn't update itself, and like on Windows it writes no log.
