// Linux glibc diagnostic probe for the dedicated CLI child only. No application
// linkage. Track requested sizes and first caller offsets without allocating
// memory, taking a stack trace, or resolving dynamic symbols inside any hook.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern void *__libc_malloc(size_t);
extern void *__libc_calloc(size_t, size_t);
extern void *__libc_realloc(void *, size_t);
extern void __libc_free(void *);

enum { slots = 1 << 19, sites = 1 << 14, top = 5 };
struct origin {
    void *caller;
    size_t bytes, count, live;
};
struct allocation {
    void *address;
    size_t bytes;
    struct origin *source;
};

static struct origin sources[sites];
static struct allocation blocks[slots];
static atomic_flag busy = ATOMIC_FLAG_INIT;
static int overflow;
static size_t before, initial_blocks, live, current, peak, total, count;

static size_t start(void *p, size_t capacity) {
    return (((uintptr_t)p >> 4) * 2654435761u) % capacity;
}

// Back-shift following entries on deletion. Avoid tombstones turning long
// runs of small temporary allocations into full table scans.
static void remove_block(void *address) {
    if (!address) return;
    size_t i = start(address, slots);
    while (blocks[i].address && blocks[i].address != address)
        i = (i + 1) % slots;
    if (!blocks[i].address) return;
    live -= blocks[i].bytes;
    blocks[i].source->live -= blocks[i].bytes;
    current--;
    for (size_t j = (i + 1) % slots; blocks[j].address; j = (j + 1) % slots) {
        size_t home = start(blocks[j].address, slots);
        if ((i + slots - home) % slots < (j + slots - home) % slots) {
            blocks[i] = blocks[j];
            i = j;
        }
    }
    blocks[i].address = NULL;
}

static void *record(void *old, void *p, size_t n, void *caller) {
    while (atomic_flag_test_and_set(&busy)) {}
    remove_block(old);
    if (p) {
        size_t k = start(caller, sites);
        size_t limit = sites;
        while (sources[k].caller && sources[k].caller != caller && limit) {
            k = (k + 1) % sites;
            limit--;
        }
        if (!limit || current >= slots-1) {
            overflow = 1;
        } else {
            struct origin *source = &sources[k];
            source->caller = caller;
            source->bytes += n;
            source->live += n;
            source->count++;
            size_t i = start(p, slots);
            while (blocks[i].address) i = (i+1) % slots;
            blocks[i] = (struct allocation){p, n, source};
            current++;
            count++;
            total += n;
            live += n;
            if (live > peak) peak = live;
        }
    }
    atomic_flag_clear(&busy);
    return p;
}

void *malloc(size_t n) {
    return record(NULL, __libc_malloc(n), n, __builtin_return_address(0));
}
void *calloc(size_t count, size_t size) {
    return record(NULL, __libc_calloc(count, size), count * size, __builtin_return_address(0));
}
void *realloc(void *old, size_t n) {
    void *p = __libc_realloc(old, n);
    if (!p && n) return NULL;
    return record(old, p, n, __builtin_return_address(0));
}
void free(void *p) {
    if (p) record(p, NULL, 0, NULL);
    __libc_free(p);
}

__attribute__((constructor)) static void begin(void) {
    before = live;
    initial_blocks = current;
}

__attribute__((destructor)) static void report(void) {
    struct origin leaders[top] = {0};
    for (size_t j = 0; j < sites; ++j) {
        struct origin s = sources[j];
        for (size_t i = 0; i < top; ++i) {
            if (s.bytes > leaders[i].bytes) {
                struct origin tmp = leaders[i];
                leaders[i] = s;
                s = tmp;
            }
        }
    }
    fprintf(stderr, "\nPERF_A01 {\"overflow\":%d,\"before_bytes\":%zu,\"before_blocks\":%zu,"
            "\"after_bytes\":%zu,\"after_blocks\":%zu,\"peak_bytes\":%zu,"
            "\"allocated_bytes\":%zu,\"allocations\":%zu,\"top\":[",
            overflow, before, initial_blocks, live, current, peak, total, count);
    int emitted = 0;
    for (size_t i = 0; i < top && leaders[i].caller; ++i) {
        struct origin s = leaders[i];
        Dl_info info;
        if (!dladdr(s.caller, &info)) continue;
        const char *module = strstr(info.dli_fname, "reference-cli") ? "cli" : "runtime";
        fprintf(stderr, "%s{\"module\":\"%s\",\"offset\":%zu,\"allocated_bytes\":%zu,"
                "\"live_bytes\":%zu,\"allocations\":%zu}", emitted++ ? "," : "", module,
                (size_t)((uintptr_t)s.caller - (uintptr_t)info.dli_fbase), s.bytes, s.live, s.count);
    }
    fprintf(stderr, "]}\n");
}
