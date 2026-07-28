#include <stdlib.h>
#include <string.h>
#include "mem.h"

void* mem_alloc(size_t size) {
    return malloc(size);
}

void* mem_realloc(void *p, size_t s) {
    return realloc(p, s);
}

void mem_free(void *p) {
    free(p);
}

void mem_copy(void *d, const void *s, size_t n) {
    memcpy(d, s, n);
}

void mem_zero(void *p, size_t n) {
    memset(p, 0, n);
}
