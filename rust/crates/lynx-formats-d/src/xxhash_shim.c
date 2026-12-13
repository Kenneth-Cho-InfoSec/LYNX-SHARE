#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

#define XXH_INLINE_ALL
#define XXH_STATIC_LINKING_ONLY
#include "xxhash.h"

uint64_t lynx_xxh3_64(const void* data, size_t len)
{
    return (uint64_t) XXH3_64bits(data, len);
}

struct LynxXxh3State
{
    XXH3_state_t state;
};

struct LynxXxh3State* lynx_xxh3_new(void)
{
    struct LynxXxh3State* s = (struct LynxXxh3State*) malloc(sizeof(struct LynxXxh3State));
    if (s != NULL)
        XXH3_64bits_reset(&s->state);
    return s;
}

void lynx_xxh3_add(struct LynxXxh3State* s, const void* data, size_t len)
{
    if (s != NULL && len > 0)
        XXH3_64bits_update(&s->state, data, len);
}

uint64_t lynx_xxh3_value(const struct LynxXxh3State* s)
{
    if (s == NULL)
        return 0;
    return (uint64_t) XXH3_64bits_digest((XXH3_state_t*) &s->state);
}

void lynx_xxh3_free(struct LynxXxh3State* s)
{
    free(s);
}
