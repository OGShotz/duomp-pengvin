// Xbox 1.0.2.1 only. What is fitted to a car: paint, wheels, every part.
//
// Layout from ACDevkit/Kerosene, research/paint/NOTES.md and src/vehmods.cpp (MIT, see
// LICENSE-Kerosene.txt), and found the same by ReVIvedMP (GPL-3.0), which also proved the two
// commands between two games. Each offset was checked again in the game's own file.
//
// The add and remove commands read the car's part list without asking whether there is one, and the
// list of parts waiting to come off holds 256 with no check on the way in. So both are checked here.
// No pointer is kept past one call. As in wardrobe.c, faults stay on this side of Rust.
#include <stdint.h>
#include <string.h>
#include <windows.h>
#ifndef GAME
#define GAME // Called as the game calls: on Windows as everything does.
#endif

typedef uint8_t byte_t;
typedef uint32_t U;
typedef uint64_t Q;
typedef struct { Q lo, hi; } Ref;
typedef struct {
    void (*init)(Q);
    void (*push)(Q);
    const Q *(*call)(void);
    Q fit, remove;
} Commands;
typedef byte_t *(GAME *Resolve)(const Ref *);
typedef byte_t *(GAME *Parts)(U);

#define VEHICLE 0xD35050
#define PARTS 0x4E68150
#define MOST_WAITING 200

#define MATCH(offset, bytes) (memcmp(base + (offset), bytes, sizeof(bytes)-1) == 0)
int paint_check(byte_t *base) {
    __try {
        // The vehicle behind a handle, and its kind.
        return MATCH(VEHICLE, "\x56\x48\x83\xec\x20\xe8\x76\x22\x70\xff\x48\x85\xc0\x74\x1e\x48\x89\xc6\x48\x8b\x00\xba\xa9\xaa\x20\xf8")
            // Its part list: vehicles only, component 0x1E.
            && MATCH(PARTS, "\x89\xc8\x25\x00\x00\x3e\x00\x3d\x00\x00\x04\x00\x75\x3a")
            && MATCH(PARTS + 0x22, "\x83\xc1\x1e")
            // What the add command runs, down to where it reads the hash, the count and the list.
            && MATCH(0x3D1E490, "\x56\x57\x48\x8b\x05\x1f\x5a\xe6\x06\x48\x85\xc0\x41\x0f\x94\xc0\x85\xd2")
            && MATCH(0x3D1E560, "\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x55\x53\x48\x81\xec\x58\x04\x00\x00\x48\x89\xce\x45\x89\xc7\x48\x89\xd7\x44\x8b\x42\x20\x8b\x89\x04\x03\x00\x00\x44\x89\xcd\x48\x8b\x96\x08\x03\x00\x00")
            // What the remove command runs.
            && MATCH(0x3D1E200, "\x41\x57\x41\x56\x56\x57\x55\x53\x48\x83\xec\x68\x48\x89\xce\x48\x8b\x49\x08\x44\x89\xc3\x89\xd5\xe8")
            && MATCH(0x3D1E226, "\x8b\x8e\x04\x03\x00\x00\x48\x8b\x96\x08\x03\x00\x00");
    } __except(EXCEPTION_EXECUTE_HANDLER) { return 0; }
}

static byte_t *parts_of(byte_t *base, const Ref *who) {
    byte_t *car = who->lo ? ((Resolve)(base + VEHICLE))(who) : 0;
    U id = car ? *(U *)(car + 0x9C) : 0;
    return id ? ((Parts)(base + PARTS))(id) : 0;
}

// Whether the game is at this car's parts. It works through both waiting lists on threads of its own, frees the list of
// what is fitted meanwhile, and gives both waiting lists back when it is through. 2 while there is one, 1 while the new
// parts are still loaded, 0 when it is at rest. -1 means disable for the session.
static int waiting(const byte_t *parts) { return *(void *const *)(parts + 0x288) || *(void *const *)(parts + 0x290); }
int paint_busy(byte_t *base, const Ref *who) {
    __try {
        byte_t *parts = parts_of(base, who);
        if (!parts || waiting(parts)) return 2;
        return (parts[0x4E9] & 0x20) != 0;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return -1; }
}

// Where the car's parts are. 0 when there are none.
Q paint_parts(byte_t *base, const Ref *who) {
    __try {
        byte_t *parts = parts_of(base, who);
        return parts ? (Q)parts : 0;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return 0; }
}

// Pairs of slot and item. -1 means disable for the session. Zero means the car has no list now.
int paint_read(byte_t *base, const Ref *who, U *pairs, U capacity) {
    __try {
        byte_t *parts = parts_of(base, who);
        if (!parts || waiting(parts)) return 0;
        U count = *(U *)(parts + 0x304);
        byte_t **list = *(byte_t ***)(parts + 0x308);
        if (count > capacity) return -1;
        if (!count || !list) return 0;
        for (U i = 0; i < count; ++i) {
            byte_t *item = list[i];
            if (!item) return 0;
            byte_t *about = *(byte_t **)(item + 0x10);
            if (!about) return 0;
            pairs[2 * i] = *(U *)(about + 0xC);
            pairs[2 * i + 1] = *(U *)(item + 0x20);
        }
        return (int)count;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return -1; }
}

// The kit and the preset the car was made with (FasterMP, paint_factory.rs, GPL-3.0-or-later). 0 while it has
// no parts yet or none at all.
int paint_kit(byte_t *base, const Ref *who, U *kit_and_preset) {
    __try {
        byte_t *parts = parts_of(base, who);
        if (!parts || !*(U *)(parts + 0x304)) return 0;
        kit_and_preset[0] = *(U *)(parts + 0x2E0);
        kit_and_preset[1] = *(U *)(parts + 0x2E4);
        return 1;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return -1; }
}

// The parts the game itself lists for one place of a car, as its own mod shop would (ACDevkit/Kerosene, src/vehmods.cpp,
// MIT, see LICENSE-Kerosene.txt). The game fills the list from memory of its own, which goes back to it.
#define PARTS_FOR 0x3817190
#define GIVE_BACK 0x4D9C130
typedef struct { U room, count; U *all; Q spare[2]; } List;
int paint_options(byte_t *base, const Ref *who, U place, U *items, U capacity) {
    __try {
        if (!MATCH(PARTS_FOR, "\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x55\x53\x48\x83\xec\x48\x4c\x89\xc6\x89\xd7\xe8")
            || !MATCH(GIVE_BACK, "\xe9\x1b\x00\x00\x00\xcc\xcc\xcc")) return -1;
        byte_t *parts = parts_of(base, who);
        if (!parts || !*(U *)(parts + 0x304)) return 0;
        byte_t *car = ((Resolve)(base + VEHICLE))(who);
        if (!car) return 0;
        List list = {0};
        ((void (GAME *)(U, U, List *))(base + PARTS_FOR))(*(U *)(car + 0x9C), place, &list);
        U n = list.all ? list.count : 0;
        if (n > capacity) n = capacity;
        for (U i = 0; i < n; ++i) items[i] = list.all[i];
        if (list.all) ((void (GAME *)(void *))(base + GIVE_BACK))(list.all);
        return (int)n;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return -1; }
}

static int full(const byte_t *waiting) { return waiting && *(const U *)(waiting + 0xC) >= MOST_WAITING; }

// 1 given to the game, 0 not now, -1 disable for the session.
int paint_change(byte_t *base, const Ref *who, const Commands *cmd, U item, int remove) {
    __try {
        byte_t *parts = parts_of(base, who);
        if (!item || !parts || !*(void **)(parts + 8) || !*(U *)(parts + 0x304)) return 0;
        // An add can also take parts off, so both lists need room.
        if (full(*(byte_t **)(parts + 0x288)) || full(*(byte_t **)(parts + 0x290))) return 0;
        cmd->init(remove ? cmd->remove : cmd->fit);
        cmd->push(who->lo);
        cmd->push(who->hi);
        cmd->push(item);
        cmd->call();
        return 1;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return -1; }
}
