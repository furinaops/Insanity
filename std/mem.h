#ifndef INSANITY_MEM_H
#define INSANITY_MEM_H

#include <stddef.h>

void* mem_alloc(size_t size);
void* mem_realloc(void *p, size_t s);
void  mem_free(void *p);
void  mem_copy(void *d, const void *s, size_t n);
void  mem_zero(void *p, size_t n);

#endif
