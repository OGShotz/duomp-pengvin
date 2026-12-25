# Duomp

![Duomp](images/banner.png)

Play GTA 6 with a friend. Same world, both on your own PCs. You send them a code, they join, that's it. No port forwarding.
Up to 6 people fit in one game.

It's still a test version so expect bugs and the odd freeze. **Copy your story save before you use it.**

| Download | What you get |
| --- | --- |
| **[Duomp Launcher (auto download)](https://github.com/Brody987/duomp/releases/latest/download/DuompLauncher.exe)** | Easiest. One exe that finds your port, installs Duomp, keeps it updated and has a Play button |
| [Duomp.zip](https://github.com/Brody987/duomp/releases/latest/download/Duomp.zip) | Install by hand once, then it updates itself when the game starts |
| [Duomp-manual.zip (no auto download)](https://github.com/Brody987/duomp/releases/latest/download/Duomp-manual.zip) | Install by hand, and it never downloads anything. You get every new version yourself |

[All versions and patch notes](https://github.com/Brody987/duomp/releases)

Windows might warn you about the launcher the first time, because I haven't paid for a certificate. If you'd rather not run an exe, take a zip.

Anyone can download it and play. If you want something changed, open an issue or a pull request and I'll have a look. Nothing goes in unless I say yes.

## What you both need

- Your own copy of the game (Xbox build 1.0.2.1) already running on a PC port. I use VODKA 0.8.1, the others are below
- The same version of this mod. 0.3.6 to 0.4.7 can still join 0.4.8, but update if you can: most of the fixes need everyone on it

## Playing on different ports

You and your friend don't have to be on the same port. **Everything except VODKA is unconfirmed and still being tested.** I only play on VODKA, so I haven't run it on the others myself.

| Port | Status | Where the mod goes |
| --- | --- | --- |
| VODKA | Works, it's what I use | `mods` next to `vodka.exe` |
| LarpCity | Unconfirmed, testing | `mods` next to the `bin` folder (or next to `larp.exe`) |
| VIctory-NVIDIA | Unconfirmed, testing | `%LOCALAPPDATA%\victory\mods` |
| Darner | Unconfirmed, testing | `%LOCALAPPDATA%\darner\mods`, and put `DARNER_MODS=1` in `darner-settings.txt` |
| larp-amd | Unconfirmed, testing | `mods` next to the `bin` folder |
| foxhound | Unconfirmed, testing | `%LOCALAPPDATA%\victory\mods` |
| VIctory Bogdy | Unconfirmed, testing | probably `%LOCALAPPDATA%\victory\mods` |
| VODKA RDNA | Unconfirmed, testing | `mods` next to `vodka.exe` |

- Your friend needs the same game build (1.0.2.1), and 0.2.55 or newer if they're on VIctory, Darner or foxhound.
- On VIctory, Darner and foxhound the host's save doesn't get shared, so you each stay in your own story save. The mod doesn't touch your saves there.
- Some ports already use F2, F3 or F6 for their own things. `quick_keys=0` in `mods\duomp\online.ini` turns F2 and F3 off, and `menu_key=F9` there opens the menu with that key instead of F6 (F1 to F24).
- **The menu never shows, but you have VISE and other mods that draw (DriveHUD, for one)?** Put `draw_with=vise` in `mods\duomp\online.ini` and [duomp_screen.luau](extras/vise/duomp_screen.luau) in VISE's `scripts` folder. VISE then draws Duomp's menu, chat and names.

Tried one? [Tell me if it worked](https://github.com/Brody987/duomp/issues/new/choose) and which port you were both on.

## How to install or update

**With the launcher:** close the game, open `DuompLauncher.exe`, press Install, then Play. That's it.

**By hand:**

These steps are for VODKA. On another port, use the folder from the table.

1. Close the game and unzip the download.
2. Press Windows+R, paste `%LOCALAPPDATA%\VODKA` and hit Enter.
3. Open the `mods` folder in there (make one if it's not there).
4. Copy both things from the zip's `mods` folder into it: `duomp.dll` and the `duomp` folder. Say yes if it asks to replace.
5. Start the game like normal and load in.

Only keep one copy of the mod in there. If you've got an older one with a different name, delete its `.dll` and folder first.

## How to play

- **F6** opens the menu.
- Hosting: **Create game**, then **Copy join code**, and send it to your friend privately. Anyone with the code can join you, so don't post it.
- **New join code** makes a new one while you play, and the old one stops working. Everyone who's in stays in.
- **Kick** (when you're hosting) throws someone out and changes the code too, so they can't come back with the old one. Both need Enter twice.
- Joining: copy the whole code, then **Join with copied code**.
- **Auto join last** (below Autohost, off at first) joins the game you were in last by itself. Only one of the two can be on.
- **Autohost** (at the top of F6, off at first) creates your game a few seconds after you're in your story. The join code stays the same.
- Next to a friend's car **tapping** F (Y or Triangle on a controller) takes your own car if it's close by, and **holding** it takes your friend's.
- **T** opens the chat, unless your phone is out. Enter sends, Esc cancels.
- **F2** marks a spot you both can see.
- **F3** twice takes you to your friend. It loads the place first, then puts you there. If they're driving it puts you in their car.
- Hold **N** to talk. Whoever is near you hears it from where you stand, and everyone in your car always does. **Experimental** in F6 has it as **Voice chat**: hold the key, open, or off. The microphone is only open while you talk and about 20 seconds after
- **Start a race** in the menu does three laps for everyone in the game. You each get your own car, all the same model.

When you join, you go into the host's story. Their save gets sent over, you restart the game and load it. Your own saves get
backed up first, and **Put my own saves back** in F6 brings them back. Rather stay in your own? Choose **Join with: my own save** in F6 before you join. Missions and some places may not match then.

## What works and what doesn't

**Works**

- Walking, driving and riding together, with the same traffic, street people, weather and time
- Guns, health, chat, clothes, car lights and indicators. PvP if the host turns it on
- Police: you both get the higher number of stars. Don't want them? The host turns on **No police or attackers** in F6
- Races for up to 6
- Friends' boats follow along properly, and boats parked at the docks are left alone
- New in 0.4.8, and only tried with pretend players so far: with 3 to 6 of you everything is shared between everyone, not just the host and the first friend. Everybody sees everybody in their seat, in cars with 4, 6 or more seats. If the driver leaves the game the car stays for whoever is still in it, and in the air somebody else gets the controls. Everyone in the car has the same waypoint
- Also new in 0.4.8: gates and doors a mission script keeps shut open for both, car paint and tuning (if it's on) changes while your friend sits in the car too, and if somebody can't be shown the chat tells you why
- New in 0.4.6, not tried much yet: shop doors, garage doors and gates one of you opens are open for both, getting in as a passenger takes one press, a pause doesn't leave the passenger behind in a second car or helicopter, and people your friend kills are dead for both
- New in 0.4.5, not tried much yet: the host's settings in F6 count for everyone. You get your own back when you leave
- New in 0.4.4, not tried much yet: the map, the menu and dying don't disconnect you from each other, boats and aircraft you've used stay visible when they're empty, police helicopters and boats are shared, and knocking each other over shows for both
- New in 0.4.1, not tried much yet: you see each other's punches and kicks when they're aimed at you or street people
- New in 0.4.0, not tried much yet: helicopters and planes follow the pilot, trailers come along behind a friend's lorry, and motorbikes and bicycles stay upright. Trains and street helicopters are separate in each game
- New, only tried with pretend players so far: the time messages take between you is made up for, so friends and their cars are shown where they are now and not where they were. `make_up_ping=0` in `mods\duomp\online.ini` turns it off for you
- New too. The body movements were played live in the real game by two people, Windows and Linux, and worked really well: each saw what the other did on their own screen. The rest has only passed the mod's own tests so far:
  - A friend's body moves the way it does on their screen, not only the closest animation here. **Friends move their whole body** under **Experimental** in F6 turns it off. If the game ends twice soon after it was first used, it turns itself off
  - Friends have an icon with their name on the minimap and the map, however far off they are. **Friends on the map** under **Experimental** turns it off
  - What a friend holds is in their hand here too: the phone, bags, food and drinks
  - **Experimental** in F6 is a new page with a switch for all of this, and for what only `online.ini` could change before
  - Their car gets the real steering, gas and brake 
  - Walking and name tags are smoother on an uneven connection, and names of friends within 60 m are hidden behind walls
  - Voice chat. `voice_key=N`, `voice_volume=100` and `voice_far=1` (heard everywhere) in `online.ini`
  - The chat says who killed you
  - More crash guards: for a crash with many mission people around, and for one as a friend got out of one car and into yours
  - People who fight die in both games, those of a mission as well, whoever of you shot them. You see what they hold, whom they aim at and when they shoot, and drivers can be hurt too
  - Whoever sits beside or behind the driver of a street or police car can be seen too, if they are armed, fight a player or belong to the story. **Passengers in street cars** under **Experimental** turns it on, for each of you: it is off at first
  - When a mission takes a friend somewhere else in a car you both sit in, you get out, go there and get in again, instead of being pushed across the map
  - Both of you need this version for the body, the pedals and the voices. With an older one the rest works as before
- Since 0.3.7: street people wear the same clothes for both of you, and police cars and taxis look like police cars and taxis for both of you

Someone on 0.4.6 or older still works like before when there are more than two of you: only the host and the first friend share everything, the others are a name tag when they're in a car.

**In there but off, because I haven't tried them enough**

You can turn these on in F6 under **Experimental**. Only the host needs them, except the last one: that has to be on for each of you before you start the game. They are in `mods\duomp\online.ini` too.

**Same car paint and tuning** is off too, but it has its own line in F6. The host turns it on and it counts for everyone.

| Line | What it does |
| --- | --- |
| `share_load=1` | A body one of you carries hangs on their shoulder for both of you |
| `share_songs=1` | The same song on the car radio, not only the same station |
| `share_scenes=1` | You see friends sit on the ground, smoke, dance and use the phone |
| `run_in_menus=1` | The map and pause menu don't stop the game while a friend is in it. Not in missions |

**Doesn't work yet**

- Cash machines pulled out of walls only change for whoever did it
- Planes with one seat only fit one of you
- Missions, money, traffic lights, voice lines and hair aren't shared
- Cars can have a different colour or different parts for your friend, unless the host turns on **Same car paint and tuning**
- Bridges that open aren't shared
- If your friend is more than 120 m away you only see them move, no guns or actions
- Reloads, guns on your friend's back and taking cover are in, but I haven't confirmed them with a real friend

## What it does with your stuff

- **No logs.** It doesn't write any and doesn't send any, to me or anyone.
- **No tracking, no accounts.**
- **It updates itself.** When the game starts it asks this GitHub page for a newer version, and if there is one it installs it before the mod loads. It only takes updates signed by me. Don't want that? F6, Update by itself: Off, or take `Duomp-manual.zip`, which never looks or downloads.
- **The launcher** only talks to this GitHub page, to get Duomp and show what's new. It doesn't need admin, and it only touches Duomp's own files in your mods folder.
- The only thing going over the internet is the game you're playing together: where you are, cars, chat, clothes, and the
  host's save when someone joins. It's encrypted and goes straight between your two PCs. If that can't work it goes through a
  public [iroh](https://github.com/n0-computer/iroh) relay, still encrypted. That's the networking library I use, and its servers also help your PCs find each other.
- `mods\duomp\host-identity.bin` is what your join code is made from. Never send it to anyone.
- ScriptHook VI, which the mod needs, keeps its own little file on your PC (`mods\duomp\shvi\shvi.log`). It doesn't get sent anywhere.

## Bugs and ideas

- **Found a bug or got an idea?** [Open an issue](https://github.com/Brody987/duomp/issues/new/choose).
- **Wrote some code?** Open a pull request. Source code only, no logging, and nothing goes in unless I say yes.

## Credits

Built with help from other open source mods, all listed in [CREDITS.md](CREDITS.md). Duomp is GPL-3.0-or-later.

Based on GotTwoApples by TideOPL and contributors: https://github.com/TideOPL/GotTwoApples

## Building it yourself

`cargo build --release` with Rust and the Visual C++ build tools on Windows. The result goes in twice, as
`mods\duomp.dll` and `mods\duomp\shvi\plugins\duomp.asi`.
