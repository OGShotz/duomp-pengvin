// What Duomp's C files use of Windows, for its Linux build. Each of their functions that is called from Rust
// runs inside Pengvin's own guard (src/linux/mod.rs, `guarded`): a fault anywhere in there ends the call, and
// Rust answers with what the __except would have. So __try is a plain block here.
#pragma once
#include <stddef.h>
#include <stdint.h>
typedef int32_t LONG;
typedef uint32_t ULONG;
#define GAME __attribute__((ms_abi))
#define __declspec(what) __attribute__((aligned(16)))
#define __try if (1)
#define __except(what) else
#define EXCEPTION_EXECUTE_HANDLER 1
static inline LONG InterlockedIncrement(volatile LONG *at) { return __atomic_add_fetch(at, 1, __ATOMIC_SEQ_CST); }
static inline LONG InterlockedExchange(volatile LONG *at, LONG to) { return __atomic_exchange_n(at, to, __ATOMIC_SEQ_CST); }
static inline LONG InterlockedCompareExchange(volatile LONG *at, LONG to, LONG was) {
    __atomic_compare_exchange_n(at, &was, to, 0, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST);
    return was;
}
static inline void *InterlockedCompareExchangePointer(void **at, void *to, void *was) {
    __atomic_compare_exchange_n(at, &was, to, 0, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST);
    return was;
}
int duomp_read(const void *from, void *to, size_t n);
#define GetCurrentProcess() 0
#define ReadProcessMemory(process, from, to, n, got) duomp_read(from, to, n)
