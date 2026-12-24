// Puts a character at a place through the game's own SetPosition, without the script call around it,
// which has frozen the game. Xbox 1.0.2.1 only. Address, bytes and arguments from VIper
// (https://github.com/viper-community/viper, GPL-3.0).
#include <stdint.h>
#include <string.h>
#include <windows.h>
#ifndef GAME
#define GAME // Called as the game calls: on Windows as everything does.
#endif

typedef uint8_t byte_t;
typedef uint64_t Q;
typedef struct { Q lo, hi; } Ref;
typedef byte_t *(GAME *Resolve)(const Ref *);
typedef void (GAME *SetPosition)(byte_t *, const float *, byte_t, byte_t, byte_t);

#define RESOLVE 0x526E340
#define SET_POSITION 0x52AE150
#define SLOT 0x178

int exact_check(byte_t *base) {
    __try {
        return memcmp(base + RESOLVE, "\x56\x48\x83\xec\x20\xe8", 6) == 0
            && memcmp(base + SET_POSITION, "\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x55\x53\x48\x83\xec\x58\x40\x8a\xac\x24\xc0\x00\x00\x00", 24) == 0;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return 0; }
}

// `warp`: it is somewhere else at once. Without it a small step leaves how it walks as it was (FasterMP, walk.rs,
// set_position_light, GPL-3.0-or-later).
// 1 moved, 0 not there or not a plain character, -1 a fault: never use it again.
int exact_place(byte_t *base, const Ref *who, float x, float y, float z, int warp) {
    __declspec(align(16)) float at[4] = {x, y, z, 0};
    __try {
        byte_t *ped = ((Resolve)(base + RESOLVE))(who);
        if (!ped || *(byte_t **)(*(byte_t **)ped + SLOT) != base + SET_POSITION) return 0;
        ((SetPosition)(base + SET_POSITION))(ped, at, 1, 1, warp != 0);
        return 1;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return -1; }
}
