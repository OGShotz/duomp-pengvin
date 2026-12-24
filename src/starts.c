// Sees every script the game starts, and refuses the ones asked for: the game reaches its script start
// (0x29DE990, `u32 start(u32 name_hash, void *args)`) through one pointer it keeps at 0x6C32278, which
// is swapped for the filter below. Nothing of the game's code is changed. Xbox 1.0.2.1 only. A refused
// start returns 0, as for a script that isn't there: the game's own callers retry then.
#include <stdint.h>
#include <string.h>
#include <windows.h>
#ifndef GAME
#define GAME // Called as the game calls: on Windows as everything does.
#endif

typedef uint8_t byte_t;
typedef uint32_t (GAME *Start)(uint32_t, void *);

#define POINTER 0x6C32278
#define START 0x29DE990
#define BLOCKS 32
#define SEEN 256

static Start start;
static volatile LONG blocks[BLOCKS];
static volatile LONG seen[SEEN];
static volatile LONG seen_next;

static GAME uint32_t filter(uint32_t hash, void *args) {
    LONG at = InterlockedIncrement(&seen_next) - 1;
    int refused = 0;
    for (int i = 0; i < BLOCKS; i++) {
        if (blocks[i] != 0 && (uint32_t)blocks[i] == hash) { refused = 1; break; }
    }
    // The top bit of the slot's partner says it was refused: kept as hash, refused in pairs.
    InterlockedExchange(&seen[(at * 2) % SEEN], (LONG)hash);
    InterlockedExchange(&seen[(at * 2 + 1) % SEEN], refused);
    return refused ? 0 : start(hash, args);
}

// 1 on, 0 the game isn't as expected, -1 a fault.
int starts_on(byte_t *base) {
    __try {
        if (memcmp(base + START, "\x56\x48\x83\xec\x20\x4c\x8b\x05", 8) != 0) return 0;
        void *was = *(void **)(base + POINTER);
        if (was == (void *)filter) return 1;
        if (was != (void *)(base + START)) return 0;
        start = (Start)(base + START);
        return InterlockedCompareExchangePointer((void **)(base + POINTER), (void *)filter, was) == was;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return -1; }
}

int starts_off(byte_t *base) {
    __try {
        return InterlockedCompareExchangePointer((void **)(base + POINTER), (void *)(base + START), (void *)filter) == (void *)filter;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return -1; }
}

void starts_block(const uint32_t *hashes, int n) {
    for (int i = 0; i < BLOCKS; i++) InterlockedExchange(&blocks[i], i < n ? (LONG)hashes[i] : 0);
}

// Copies starts seen since `from` into `out` as (hash, refused) pairs; returns the new `from`.
LONG starts_seen(LONG from, uint32_t *out, int room, int *got) {
    LONG to = seen_next;
    if (to - from > SEEN / 2) from = to - SEEN / 2;
    int n = 0;
    for (LONG i = from; i < to && n + 2 <= room; i++) {
        out[n++] = (uint32_t)seen[(i * 2) % SEEN];
        out[n++] = (uint32_t)seen[(i * 2 + 1) % SEEN];
    }
    *got = n / 2;
    return to;
}
