// C interface to the SnapEye virtual camera ring reader (crates/studio-vcam-ffi).
#pragma once
#include <stddef.h>
#include <stdint.h>

typedef struct SnapEyeVcamReader SnapEyeVcamReader;

// Open a reader on the ring file at `path`. The file may appear later.
SnapEyeVcamReader *snapeye_vcam_reader_new(const char *path);
// Fill `out` (width*height*4 bytes, BGRA) with the picture. 1 = from SnapEye, 0 = no-signal card, -1 = bad arguments.
int32_t snapeye_vcam_reader_frame(SnapEyeVcamReader *r, uint32_t width, uint32_t height, uint8_t *out, size_t out_len);
void snapeye_vcam_reader_free(SnapEyeVcamReader *r);
