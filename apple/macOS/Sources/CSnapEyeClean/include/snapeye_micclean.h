// C interface to the quick-mode microphone clean-up (crates/snapeye-micclean-ffi).
// Interleaved 48 kHz stereo float32, processed in place; the sound comes out
// snapeye_micclean_latency() frames late.
#ifndef SNAPEYE_MICCLEAN_H
#define SNAPEYE_MICCLEAN_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct snapeye_micclean snapeye_micclean;

snapeye_micclean *snapeye_micclean_new(void);
uint32_t snapeye_micclean_latency(void);
void snapeye_micclean_process(snapeye_micclean *handle, float *samples, size_t frames);
void snapeye_micclean_free(snapeye_micclean *handle);

#ifdef __cplusplus
}
#endif

#endif
