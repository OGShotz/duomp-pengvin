// Xbox 1.0.2.1 only. ABI and offsets from ACDevkit/Kerosene, research/wardrobe/NOTES.md
// and src/metaped.cpp (see LICENSE-Kerosene.txt). No pointers survive the script tick.
// Keep structured exception handling inside this C boundary, away from Rust frames.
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
    Q wear, remove;
} Commands;
typedef byte_t *(GAME *Resolve)(const Ref *);
typedef byte_t *(GAME *Meta)(U);
typedef byte_t *(GAME *Build)(byte_t *, U, U, U);
typedef byte_t (GAME *Ready)(const byte_t *);
typedef void *(GAME *Load)(byte_t *, const byte_t *, U, const float *, void *, void *);

#define MATCH(offset, bytes) (memcmp(base + (offset), bytes, sizeof(bytes)-1) == 0)
int wardrobe_check(byte_t *base) {
    __try {
        return MATCH(0x526E340, "\x56\x48\x83\xec\x20\xe8")
            && MATCH(0xFE83B0, "\x89\xc8\x25\x00\x00\x3e\x00\x3d\x00\x00\x06\x00")
            && MATCH(0x1A67930, "\x56\x57\x55\x53\x48\x83\xec\x28\x44\x89\xc0\x44\x89\xc5")
            && MATCH(0x19E4DD0, "\x56\x57\x48\x83\xec\x28\x48\x89\xce\x48\x8d\x7c\x24\x20")
            && MATCH(0x7A0E80, "\x56\x57\x48\x83\xec\x78\x4c\x89\xc8\x4c\x8b\x8c\x24\xb8");
    } __except(EXCEPTION_EXECUTE_HANDLER) { return 0; }
}

// -1 means disable for the session. Zero means the ped isn't ready yet.
int wardrobe_read(byte_t *base, const Ref *who, Q *items, U capacity) {
    __try {
        byte_t *ped = ((Resolve)(base + 0x526E340))(who);
        if (!ped) return 0;
        U ecs = *(U *)(ped + 0x9C);
        if (!ecs) return 0;
        byte_t *meta = ((Meta)(base + 0xFE83B0))(ecs);
        if (!meta) return 0;
        U count = *(U *)(meta + 0x160);
        if (count > capacity) return -1;
        byte_t **blocks = (byte_t **)(meta + 0x168);
        for (U i = 0; i < count; ++i) {
            byte_t *block = blocks[i / 3];
            if (!block) return 0;
            byte_t *def = *(byte_t **)(block + 40 * (i % 3));
            if (!def) return 0;
            U item = *(U *)(def + 0x50);
            items[i] = item;
            // Some story components have no key. A failed optional read must not
            // disable the whole wardrobe. Copy only the checked pack identifier.
            const void *record = *(void **)(block + 40 * (i % 3) + 8);
            byte_t bytes[44];
            if (!item || !record || !ReadProcessMemory(GetCurrentProcess(), record, bytes, sizeof bytes, NULL)) continue;
            for (U offset = 0; offset <= 32; offset += 4) {
                const byte_t *k = bytes + offset;
                if (*(const U *)k == item && k[11] == 0xff && (k[8] == 1 || k[8] == 17)) {
                    items[i] |= (Q)*(const U *)(k + 4) << 32;
                    break;
                }
            }
        }
        return (int)count;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return -1; }
}

// Request the donor model's look zero without creating or changing any ped.
// ABI from ACDevkit/Kerosene src/looks.cpp. Only called with Untested extras on.
typedef Q (GAME *FindModel)(Q, U *, byte_t);
typedef byte_t *(GAME *FirstLook)(byte_t *, U, U);
static int request_kit(byte_t *base, Q model) {
    if (!MATCH(0xBF810, "\x56\x57\x55\x53\x48\x85\xc9\x74\x4b\x44\x8b\x15")
        || !MATCH(0x5B56080, "\x56\x57\x55\x53\x48\x83\xec\x28\x48\x89\xce\xc7\x41\x08\x00\x00\x03\xff")) return 0;
    U number = 0x3fffff;
    if (!((FindModel)(base + 0xBF810))(model, &number, 1)) return 0;
    number &= 0x3fffff;
    if (number == 0x3fffff) return 0;
    __declspec(align(16)) byte_t key[16] = {0}, out[16] = {0}, callbacks[64] = {0};
    __declspec(align(16)) float pos[4] = {0};
    ((FirstLook)(base + 0x5B56080))(key, number, 0);
    if (!*(U *)key) return 0;
    ((Load)(base + 0x7A0E80))(out, key, 0, pos, callbacks, callbacks + 32);
    return memcmp(out, key, 12) == 0;
}

// One item per operation. Rebuild the key for THIS ped, never accept a key from the wire.
// 0 refused, 1 loading, 2 submitted. No completion callbacks referencing a despawned ped.
int wardrobe_change(byte_t *base, const Ref *who, const Commands *cmd, U item, U pack, Q donor, int remove, int request, int extras) {
    __declspec(align(16)) byte_t key[16] = {0}, out[16] = {0}, delegates[64] = {0};
    __declspec(align(16)) float position[4] = {0};
    __try {
        byte_t *ped = ((Resolve)(base + 0x526E340))(who);
        if (!ped || !*(void **)(ped + 0x28)) return 0;
        if (!remove) {
            byte_t *model = *(byte_t **)(ped + 0x20);
            if (!model) return 0;
            U type = *(U *)(model + 0x264);
            U gender = type != 0 && type != 0xF6A70676;
            ((Build)(base + 0x1A67930))(key, item, gender, 0);
            if (*(U *)key != item || key[11] != 0xff) {
                if (!donor) return 0;
                if (!extras) return 3;
                // Don't issue an asset request until the kit is registered.
                return !request || request_kit(base, donor) ? 1 : 0;
            }
            if (pack) {
                // The pair is in the local kit catalog. Build flags locally.
                *(U *)(key + 4) = pack;
                key[8] = (byte_t)((gender << 4) | 1);
                key[9] = 4;
            }
            key[10] = 15;
            if (!((Ready)(base + 0x19E4DD0))(key)) {
                if (request) {
                    ((Load)(base + 0x7A0E80))(out, key, 0, position, delegates, delegates + 32);
                    if (memcmp(out, key, 12)) return 0;
                }
                return 1;
            }
        }
        cmd->init(remove ? cmd->remove : cmd->wear);
        cmd->push(who->lo);
        cmd->push(who->hi);
        if (remove) {
            cmd->push(item);
            cmd->call();
            return 2;
        }
        cmd->push(*(Q *)key);
        cmd->push(*(U *)(key+8));
        cmd->push(1);
        const Q *result = cmd->call();
        return result && (*result & 255) ? 2 : 0;
    } __except(EXCEPTION_EXECUTE_HANDLER) { return -1; }
}
