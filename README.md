# Duomp for Pengvin (Linux)

[Duomp](https://github.com/Brody987/duomp) lets you play GTA VI with friends, up to 6 in one game. The original is a Windows mod. This is version **0.4.8** changed to run as a native mod in **Pengvin on Linux**.

Someone on Linux with this and someone on Windows with Duomp 0.4.8 play in the same game: the codes, the connection and the messages are the same.

> **Early test version.** It works in the real game: on 24 December 2026 someone on Linux with this (0.4.8) hosted, and someone on Windows (LarpMoreBetter) joined and played along. That's one pair of PCs so far, so expect bugs and crashes, and copy your saves first. It has also been tried with a pretend game, and against the unchanged Windows version, each side hosting and each side joining.

Our version also has things the original doesn't: a guard against a freeze from shared car damage, names and health bars that can be off or only show from 100 m, joining with your own save, and doors that work on LarpMoreBetter. **On Windows** it's the file that ends in `-windows.zip` in the [newest release](https://github.com/OGShotz/duomp-pengvin/releases/latest) (source and readme in the [windows branch](https://github.com/OGShotz/duomp-pengvin/tree/windows)).

## What you need

- **Pengvin 0.3.0 or newer, the native Linux version** (its mod interface has to be 1.4). If you run Windows VODKA or LARP through Proton instead, you want the [original Duomp](https://github.com/Brody987/duomp/releases/tag/v0.4.8), not this.
- GTA VI version **1.0.2.1**, already working in Pengvin
- Everyone on Duomp **0.4.8**. Versions from 0.3.6 can join, but share less
- A 64-bit Linux with glibc 2.35 or newer (Ubuntu 22.04, Fedora 36, current Arch or SteamOS, or later)
- For copying the join code: `wl-clipboard` on Wayland, or `xclip` on X11. Without them it works through a file, see below

## Install

Close the game, open a terminal (**Konsole** on KDE and the Steam Deck's desktop) and paste this:

```sh
curl -fsSL https://raw.githubusercontent.com/OGShotz/duomp-pengvin/pengvin/install.sh | bash
```

That's all: it downloads Duomp, checks the download, copies your saves to a folder in your home, puts Duomp in the mods folder that Pengvin uses and switches it on. It needs no password. Then start the game, load your save, and after a few seconds a message says **F6 opens the menu**.

- **Update:** the same line again. Your settings stay.
- **Remove:** `curl -fsSL https://raw.githubusercontent.com/OGShotz/duomp-pengvin/pengvin/install.sh | bash -s -- --remove`
- **Another mods folder**, for example of a Pengvin profile: put `-s -- /path/to/mods` after `bash`.

You can [read the script](install.sh) first if you like.

<details>
<summary>Install by hand instead</summary>

1. **Copy your saves** somewhere safe.
2. Close the game.
3. Download `duomp-pengvin-0.4.8.tar.gz` from [Releases](../../releases).
4. Open the **Pengvin Launcher → Mods**. It shows your mods folder. If there's none yet, pick one there, for example `~/pengvin-mods`.
5. Unpack the download into that folder:

   ```sh
   tar -xzf ~/Downloads/duomp-pengvin-0.4.8.tar.gz -C ~/pengvin-mods
   ```

   You should now have `~/pengvin-mods/duomp/mod.toml`, with `libduomp.so`, `duomp-net` and `duomp-voice` beside it.
6. Back in **Mods**, switch **Duomp** on. New mods start switched off.
7. Start the game and load your save. After a few seconds a message says **F6 opens the menu**.

To update, close the game and unpack the new version over the old one. To remove it, delete the `duomp` folder.

</details>

## Play

**F6** opens the menu, the arrow keys move and Enter picks.

| | |
|---|---|
| **Host** | Create game, then Copy join code. Send the code to your friend privately: anyone with it can join |
| **Join** | Copy the whole code, then Join with copied code |
| **Chat** | T (Enter sends, Esc cancels). Not while your phone is out |
| **Your car or your friend's**, when both are close | Tap F (Y or Triangle on a controller) for your own, hold it for your friend's |
| **Auto join last**: joins the game you were in last when GTA starts | Under **Join a game** in F6. Only one of the two can be on |
| **Autohost**: your game is created by itself when GTA starts | Under **Host a game** in F6. Off at first, and the join code stays the same |
| **Go to your friend** | F3 twice, or Teleport to friend in the menu |
| **Mark a spot** | F2 |
| **Talk** | Hold N. Whoever is near you hears it from where you stand, and everyone in your car always does. **Voice chat** under **Player settings** in the menu: hold the key, open, or off. The microphone is only open while you talk and about 20 seconds after. The key and how loud voices are can be changed there too |
| **Names and health bars** | In the menu: always, only when someone is over 100 m away, or off. It counts on your PC only |
| **Friends are where you see them** | New: the time messages take between you is made up for, so a friend's car isn't shown a metre or more behind any more. It counts on your PC only. `make_up_ping=0` in `online.ini` turns it off |
| **Street cars and people closer** | New: the traffic and the people around you are shown closer to where the host has them, also over a long way (200 to 300 ms), and people are no longer made anew when they fall behind |
| **Fewer cars and people for the host** | New: the host's streets have half of what the game would make, so there is less to share. **Vehicle settings** in the menu changes the cars and **Host a game** the people, up to 100% |
| **Races you drive to** | New: whoever opens one under **Race** tells everybody, and the start is on the map. Drive there, pick one of 21 upgraded cars or keep your own, and tap the horn or press `;` when you are ready. Then you line up side by side. You can also say **Not this time** |
| **NPC opponents** | New: up to 5 of them in a race, easy, medium or hard. They learn a track from the best lap the host drives on it |
| **Races on your own tracks** | New: **Race** in F6, **Build a new track**, then drive over any roads the game has and press `;` or tap the horn for each waypoint (`'` or holding the horn takes the last one back). Friends need no file for it. Each track is a small file in the `tracks` folder, beside `online.ini`, that you can pass on |
| **A menu in order** | New: F6 has pages for hosting, joining, racing, the world, vehicles, players and what is experimental. What you want while you play, like the join code and teleporting, is on the first one |
| **No big trucks** | New: lorries and their trailers stay out of the traffic while you play together, as they bounce about in the other game. The host decides. **Big trucks and trailers** under **Vehicle settings** brings them back |
| **What friends hold** | New: a friend's phone, bag, food or drink is in their hand here too |
| **Fights** | New: people who fight die in both games, those of a mission as well, whoever of you shot them. You see what they hold, whom they aim at and when they shoot, and drivers can be hurt too |
| **Passengers in street cars** | New, and off at first: whoever sits beside or behind the driver of a street or police car, if they are armed, fight a player or belong to the story. Turn it on under **Vehicle settings**, each of you |
| **A mission takes a friend elsewhere in a car** | New: whoever sits in that car with them gets out, goes there and gets in again, instead of being pushed across the map |
| **Friends on the map** | New: an icon with their name on the minimap and the map, however far off they are |
| **Friends move their whole body** | New: a friend's body moves the way it does on their screen, not only the closest animation here. In cars and on bikes too, with a switch of its own. The six people in the street nearest to you move as in the host's game too. If the game ends twice soon after it was first used, it turns itself off |
| **Same car paint and tuning** | Off at first. The host turns it on in the menu, and it counts for everyone |

Made for long ways: with a ping of 200 to 300 and a packet lost now and then, nearly everything arrives in time, where most of it was dropped before (measured on a pretend line). Everyone needs our version 11 or newer for that, as each side sends its own part.

**Take version 12 or newer, all of you.** Our versions before it could end the game by themselves some minutes after a friend's character was given a phone, a bag or a weapon. That was our bug.

New too: a friend's car gets the real steering, gas and brake, walking and name tags are smoother, names within 60 m are hidden behind walls, and the chat says who killed you. Both of you need this version for the bodies, the pedals and the voices. **The body movements were played live in the real game by two people, Linux and Windows, and worked really well: each saw what the other did on their own screen.** The rest has passed the mod's own tests but hasn't been confirmed in the real game yet.

**No voice?** Your system needs ALSA's library (`libasound2` or `alsa-lib`) and, with PipeWire, its ALSA part (`pipewire-alsa`). Most have both.

**If the clipboard doesn't work**, use the files in `<your mods folder>/.pengvin/data/duomp/`:

- Hosting: after Copy join code, your code is in `my-code.txt`
- Joining: save your friend's code as `friend-code.txt`, then choose Join with copied code

## Playing the host's story

Rather stay in your own story? Choose **Join with: my own save** in the menu before you join. Missions and some places may not match then.

As on Windows, the host's newest story save goes to whoever joins, if they don't have it yet. A box says when it has arrived. Then:

1. Close the game and start it again. You load into the host's story and join by yourself.
2. **Your own saves are kept**: a copy of all of them is made first, beside them. **Put my own saves back** in the menu brings them back at the next start.

Rather stay in your own story? Pick **Saves change at next start (Enter to stop that)** in the menu before you close the game. You can go on playing together in your own stories.

Duomp looks for your saves where Pengvin keeps them, those of your profiles too, and takes the ones you played with last. If it picks the wrong folder, write the right one (the path you see under Saves in the Pengvin Launcher) in a file called `saves-folder.txt` in `<your mods folder>/.pengvin/data/duomp/`.

## What's different from Windows

Everything you can do in the game is there. What differs is around it:

- **It doesn't update itself.** When Duomp for Windows moves on to a version that doesn't fit this one any more, this one has to be brought up to date first. Get it from [Releases](../../releases).
- F3 also changes Pengvin's own performance overlay. `quick_keys=0` in `online.ini` turns off Duomp's F2 and F3; the menu can still teleport you. `menu_key=F9` there opens the menu with that key instead of F6 (F1 to F24).
- In the chat you type with your own keyboard layout, but letters that need AltGr or an accent key first may not work.
- **It writes a log**, on your PC only: `<your mods folder>/.pengvin/logs/duomp.log`. The original doesn't, but this one is new and needs it to find bugs.

## When something goes wrong

| | |
|---|---|
| Duomp isn't in the Mods list | The folder has to be `<mods folder>/duomp/mod.toml`, not one folder deeper |
| "needs a newer Pengvin" | Update Pengvin to 0.3.0 or newer |
| F6 does nothing | Look in `duomp.log`. The last lines say why it didn't start |
| "Pengvin doesn't let Duomp on the internet" | `mod.toml` has to have the line `network = true` |
| The game won't start any more | Switch Duomp off in Mods. Or put `crash_guards=0` in `.pengvin/data/duomp/online.ini` and try again |

Send `duomp.log` and say what you were doing right before. **Never post your join code or `host-identity.bin`.** Please don't report bugs of this version to the makers of Duomp or Pengvin: neither made it.

## How it works

Pengvin cuts the game off from the internet. So the part that talks to your friends is a small program of its own, `duomp-net`, which the mod starts through Pengvin's own mod interface. It ends when the game does. As in the original it goes straight between your PCs, encrypted, or through a public [iroh](https://github.com/n0-computer/iroh) relay if that can't work.

What was added for Linux is in [`src/linux`](src/linux), [`src/wire.rs`](src/wire.rs), [`src/bin/duomp-net.rs`](src/bin/duomp-net.rs) and [`pengvin`](pengvin). To build it yourself on Linux, with Rust and a C compiler:

```sh
cargo build --release --lib --bin duomp-net
cargo build --release -p duomp-voice
```

Then put `target/release/libduomp.so`, `target/release/duomp-net`, `target/release/duomp-voice` and `pengvin/package/mod.toml` in one folder called `duomp`.

## Credits and licence

GPL-3.0-or-later, like the original. All of this is built on other people's work:

- **[Duomp](https://github.com/Brody987/duomp)** by Brody987: the mod itself. [Its own readme](README-DUOMP.md) and [credits](CREDITS.md)
- **[PengVIn](https://github.com/bit-twins/PengVIn-for-RDNA1)**, GPL-3.0-or-later: its mod interface (`pengvin/pengvin-mod`, unchanged) and how its own mods make people and cars
- **ScriptHook VI**, GPL-3.0, as built by [4PlayersCoop](https://github.com/vyksav/4PlayersCoop): what this replaces on Linux, and several of the game's places
- **NativeDB**, CC BY 4.0: the names of the game's functions

This is an unofficial fan project. It isn't made or approved by any of them, or by Rockstar Games.
