# Credits

## The original

**[Duomp](https://github.com/Brody987/duomp) by [Brody987](https://github.com/Brody987)** and contributors, GPL-3.0-or-later. This is a changed version of their 0.4.8: the mod itself, its way of connecting friends and most of what it shares are theirs. Please don't report problems with our version to them.

## This version

By **[OGShotz](https://github.com/OGShotz)**, written with Claude (Anthropic) and tried in the real game with friends. GPL-3.0-or-later as well, and offered back to the original as pull requests. Built on the projects below where they are named. Among other things:

- **Linux:** the port to PengVIn, with its installer
- **Friends:** their whole body movements, also in cars and on bikes, what they hold, voice chat, friends on the map, places that fit better at a high ping and with a slow PC
- **The street:** people who fight, aim and die for everyone, drivers and passengers, police cars, the bodies of people in the street
- **Connection:** an even pace over long and bad lines, what matters most goes first
- **Crashes and stutters:** more crash guards, objects and weapons asked for the way the game's own scripts do it, no more long search for free memory with each street car
- **Playing together:** following a friend whom a mission moves, a tap for your own car and a hold for a friend's, Autohost and Auto join last, the Experimental page, notices that can be turned off

## Projects it is built on

Parts of Duomp, of the original and of this version, are built on or worked out from these projects. Thanks to everyone behind them.

Based on GotTwoApples by TideOPL and contributors: https://github.com/TideOPL/GotTwoApples

| Project | Licence | Used for |
| --- | --- | --- |
| [FasterMP](https://github.com/traidy2222/FasterMP) | GPL-3.0-or-later | movement and steering, crash guards, lock order, full speed, checkpoint beams, race loop and start, car lights, wheels, police cars and taxis, car parts, room checks, weapons, damage, street people's looks, doors, going to a friend, the world behind the map, sitting and emotes, how helicopters and planes follow, seats, punches, walking, carried bodies, bags and drinks in the hand, songs on the radio, how bodies move, pedals, voice chat, friends on the map, phones |
| [GotTwoApples](https://github.com/TideOPL/GotTwoApples) | GPL-3.0-or-later, credit required | wheels, car lights, car kits and presets (through FasterMP, changed), songs on the radio |
| [ReVIved-MP](https://github.com/ReVIvedMP/ReVIved-MP) | GPL-3.0-or-later | exact positioning, picking the nearest car, dropping unfinished cars, where car parts are kept |
| [larp-coop](https://github.com/d1ll3x3/larp-coop) | GPL-3.0-or-later | steering check, aiming crash, reloads, being in cover |
| [gta6coop](https://github.com/TalonEye/gta6coop) | GPL-3.0-or-later | the names of the missions' scripts, aiming crash |
| [VI:MP](https://github.com/VI-MP/VI-MP) | GPL-3.0 | finding thrown weapons, full speed, carried bodies |
| [AmericasM](https://github.com/Vonsek/AmericasM) | AGPL | snapshot and car checks, places the game crashes at (studied, written from scratch) |
| [LuzLink](https://github.com/acuteflower/luzlink) | MIT, see LICENSE-LuzLink.txt | gun lights and parts, falling over, door numbers |
| [Kerosene](https://github.com/ACDevkit/Kerosene) | MIT, see LICENSE-Kerosene.txt | outfit lists, car paint and parts, police and taxi kits, sitting and emotes, ending the police search |
| [SixMP](https://sixmp.online) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | the times in its research note "driverless cars" (through FasterMP, no code) |
| [menyoo-dx12](https://github.com/joeplenty/menyoo-dx12) | MIT | the idea of shared stars |
| [4PlayersCoop](https://github.com/vyksav/4PlayersCoop) | GPL-3.0 | its build of ScriptHook VI |
| [PengVIn](https://github.com/bit-twins/PengVIn-for-RDNA1) | GPL-3.0-or-later | its mod interface (`pengvin/pengvin-mod`, unchanged), how its own mods make people and cars |
| NativeDB | CC BY 4.0 | function names |
| [iroh](https://github.com/n0-computer/iroh) | MIT / Apache-2.0 | networking |
| [cpal](https://github.com/RustAudio/cpal) | Apache-2.0 | microphone and speakers |
| [opus-pure](https://github.com/stephenberry/opus-pure) | BSD-3-Clause, see LICENSE-voice.txt | packing voices |
| [nnnoiseless](https://github.com/jneem/nnnoiseless) | BSD-3-Clause, see LICENSE-voice.txt | taking the noise out of voices |
