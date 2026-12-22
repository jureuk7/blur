// SPDX-License-Identifier: GPL-2.0-or-later
// Return a partially processed packet, then signal failure. The host must discard
// even the samples written before the error.
#include <stdbool.h>
#include <stddef.h>
static unsigned calls;
void *rgmask_create(bool *personal) { *personal = true; return &calls; }
void rgmask_destroy(void *p) { (void)p; }
bool rgmask_process(void *h, float *pcm, size_t n, bool t, bool r, size_t frames)
{
    (void)frames; (void)h; (void)t; (void)r;
    for (size_t i=0; i<n; ++i) pcm[i] = .75f;
    return ++calls == 1;
}
