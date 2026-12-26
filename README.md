# Duomp, our version (Windows)

![Duomp](images/banner.png)

Play GTA VI with friends: the same world, each on your own PC, up to 6 in one game. The host sends a code and the others join. No port forwarding.

This is a changed version of **[Duomp](https://github.com/Brody987/duomp) 0.4.8 by Brody987**. The mod itself is theirs, the changes are [ours](CREDITS.md). Please report problems with this version [here](https://github.com/OGShotz/duomp-pengvin/issues), not to them.

## Download

**[The newest version](https://github.com/OGShotz/duomp-pengvin/releases/latest)**: take the file that ends in `-windows.zip`. [All versions](https://github.com/OGShotz/duomp-pengvin/releases).

**On Linux with PengVIn?** That's the [Linux version](https://github.com/OGShotz/duomp-pengvin/tree/pengvin). Windows and Linux play together.

It's a test version, so expect bugs. **Copy your saves before you use it.** Everyone needs version 12 or newer, because the ones before have a crash of our own. It also plays with the original 0.4.8, but the new things only work between players who both have ours.

## What you need

- Your own copy of the game (Xbox build **1.0.2.1**), already running on a PC port
- We play on **LarpMoreBetter** and with friends on **PengVIn (Linux)**. The original's author plays on **VODKA**. The [original's readme](README-DUOMP.md) lists other ports, which haven't been confirmed

## Install or update

1. Close the game and unzip the download.
2. Open the folder with the game's exe (`larp.exe` or `vodka.exe`). For VODKA, press Windows+R and paste `%LOCALAPPDATA%\VODKA`.
3. Copy the `mods` folder from the zip into it and say yes to replacing.
4. Start the game, load your save and press **F6**.

It doesn't update itself. For a new version, do the same again: your settings stay.

## How to play

| | |
|---|---|
| **Menu** | F6. Arrows and Enter |
| **Host** | Create game, then Copy join code. Send it privately: anyone with it can join |
| **Join** | Copy the whole code, then Join with copied join code |
| **Autohost** | Creates your game a few seconds after you're in your story. The join code stays the same |
| **Auto join last** | Joins the game you were in last instead. Only one of the two can be on |
| **Chat** | T. Enter sends, Esc cancels. Not while your phone is out |
| **Voice chat** | Hold N |
| **Getting into a car** | F, or Y / Triangle. Next to two cars, tap for your own and hold for your friend's |
| **Mark a spot** | F2 |
| **Go to your friend** | F3 twice, or Teleport to friend in the menu |

When you join, you play in the host's story: their save is sent over, you restart the game and load it. Your own saves are backed up first, and **Put my own saves back** in F6 brings them back. You can also join with your own save.

## What our version adds

- **Friends move as on their own screen**, on foot, in cars and on bikes, and you see what they hold
- **Voice chat**, and friends on the map with their name
- **NPCs fight, aim and die for everyone**, drivers too. Armed passengers in street cars can be switched on
- **Better over long distances** and with a friend on a slow PC
- **More crash guards**, and no more short freeze for each street car when you join
- **When a mission moves one of you**, the other one follows
- **No big trucks in the traffic**: lorries and their trailers bounced about in the other game. The host decides, and *Big trucks and trailers* on the Vehicles page brings them back
- **Races you drive to**: whoever opens one in *Race* tells everybody, and the start is on the map. Drive there, pick one of 21 upgraded cars or keep your own, and tap the horn or press `;` when you are ready. Then you line up side by side. You can also say *Not this time*
- **NPC opponents**: up to 5 of them in a race, easy, medium or hard. They learn a track from the best lap the host drives on it
- **Races on your own tracks**: *Race* in F6, *Build a new track*, then drive over any roads the game has and press `;` or tap the horn for each waypoint (`'` or holding the horn takes the last one back). Friends need no file for it. Each track is a small file in `mods\duomp\tracks` that you can pass on
- **A menu in order**: F6 has pages for hosting, joining, racing, the world, vehicles, players and what is experimental, with a switch for nearly all of this

What changed in each version is on the [releases page](https://github.com/OGShotz/duomp-pengvin/releases), with what has been tried in the real game and what hasn't. Most of what the original can and can't share is in [its readme](README-DUOMP.md).

## Your data

- It writes no log of its own and sends nothing to us. ScriptHook VI, which it needs, keeps a small file on your PC (`mods\duomp\shvi\shvi.log`).
- What goes over the internet is the game you play together. It's encrypted and goes straight between your PCs, or through a public [iroh](https://github.com/n0-computer/iroh) relay if that can't work.
- **Never send your join code to strangers, or `mods\duomp\host-identity.bin` to anyone.**

## Build it yourself

`cargo build --release` with Rust and the Visual C++ build tools. The result goes in twice, as `mods\duomp.dll` and `mods\duomp\shvi\plugins\duomp.asi`.

## Credits and licence

GPL-3.0-or-later, like the original. Everyone whose work is in here is in [CREDITS.md](CREDITS.md).
