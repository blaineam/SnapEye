// C interface of the Studio engine host (crates/studio-host-ffi). Requests and replies are JSON text in the wire
// format of design/STUDIO-PROTOCOL.md.
#ifndef SNAPEYE_STUDIO_H
#define SNAPEYE_STUDIO_H
typedef struct SnapEyeStudio SnapEyeStudio;
// Start the engine. Either path may be NULL (recordings go to the temp folder; key bindings are not saved).
SnapEyeStudio *snapeye_studio_new(const char *recordings_dir, const char *keys_file);
// One request against the engine. Returns NULL for NULL/invalid input; free the reply with snapeye_studio_string_free.
char *snapeye_studio_dispatch(SnapEyeStudio *h, const char *request);
void snapeye_studio_string_free(char *s);
// Copy the newest program picture (RGBA, top row first) into out. Returns 1 and sets *width/*height when copied,
// 0 when there is none yet or out_len is too small, -1 for bad arguments. preview != 0 asks for the preview picture
// instead (produced only once asked for, so the first call returns 0).
int snapeye_studio_frame(SnapEyeStudio *h, int preview, unsigned *width, unsigned *height, unsigned char *out, unsigned long out_len);
// 1 while the autopilot is armed and wants the microphone.
int snapeye_studio_pilot_listening(SnapEyeStudio *h);
// Mono float samples for the autopilot at `rate` Hz.
void snapeye_studio_pilot_feed(SnapEyeStudio *h, const float *samples, unsigned long count, unsigned rate);
// Virtual camera: create the picture ring file at ring_path (the camera extension reads it) and feed it the program
// picture as BGRA. 1 on success, 0 on failure. vcam_stop shows readers the no-signal card.
int snapeye_studio_vcam_start(SnapEyeStudio *h, const char *ring_path);
void snapeye_studio_vcam_stop(SnapEyeStudio *h);
// Virtual microphone: audio output device names as JSON (free with snapeye_studio_string_free); play the program
// sound into the named device (a virtual cable such as BlackHole). macOS only; 1 on success, 0 on failure.
char *snapeye_studio_mic_devices(void);
int snapeye_studio_mic_start(SnapEyeStudio *h, const char *device);
void snapeye_studio_mic_stop(SnapEyeStudio *h);
// Push a camera picture (RGBA, top row first) into a source registered with the source_add press. 1 accepted,
// 0 unknown source / engine not running / wrong length, -1 bad arguments.
int snapeye_studio_source_frame(SnapEyeStudio *h, const char *source_id, unsigned width, unsigned height, const unsigned char *rgba, unsigned long len);
// The same for a BGRA camera buffer with row padding: stride = bytes per row, opaque != 0 ignores alpha (BGRX).
int snapeye_studio_source_frame_bgra(SnapEyeStudio *h, const char *source_id, unsigned width, unsigned height, unsigned long stride, const unsigned char *bgra, int opaque);
// Register the app's own MP4 writer/reader (AVAssetWriter / AVAssetReader): recordings and ISO re-renders then go
// through it ahead of GStreamer. Pass NULL for any function to clear. Contracts: see crates/studio-video/src/callbacks.rs.
// writer: create -> handle (NULL fails); write: top-down BGRA + stride + time in microseconds, 0 ok; finish -> picture count.
void snapeye_studio_set_sink_callbacks(void *user,
    void *(*create)(void *user, const char *path, unsigned w, unsigned h, unsigned fps_num, unsigned fps_den),
    int (*write)(void *user, void *handle, const unsigned char *bgra, unsigned w, unsigned h, unsigned stride, unsigned long long pts_us),
    long long (*finish)(void *user, void *handle),
    // optional (NULL = video only): interleaved float samples, `frames` sample frames of `channels` (1 or 2) at `rate`,
    // gap-free from the start of the file; at_us = position of the first sample. Encode AAC and mux with the video.
    int (*write_audio)(void *user, void *handle, const float *samples, unsigned frames, unsigned channels, unsigned rate, unsigned long long at_us));
// reader: open -> handle + size; next copies the next picture as tightly packed top-down RGBA, returns 1 / 0 at end / <0 error.
void snapeye_studio_set_reader_callbacks(void *user,
    void *(*open)(void *user, const char *path, unsigned *w, unsigned *h),
    int (*next)(void *user, void *handle, unsigned char *rgba, unsigned long capacity, unsigned long long *pts_us),
    int (*rewind)(void *user, void *handle),
    void (*close)(void *user, void *handle),
    // optional (NULL = silent re-renders): fill `out` with `frames` interleaved stereo float samples at 48 kHz starting
    // at_us into the file, zero-padded past the end; return the number of real sample frames (0 = no sound, <0 error).
    int (*read_audio)(void *user, void *handle, unsigned long long at_us, unsigned frames, float *out));
// Live H.264 in (a phone's camera over the network): the app's decoder (VideoToolbox). create(w,h) -> handle (NULL on failure)
// when a parameter set or a new size arrives; push Annex-B bytes with their time (0 ok, <0 error); latest copies the newest
// decoded picture since the last call as tightly packed top-down RGBA + its time, returns 1 or 0 for none; destroy releases.
void snapeye_studio_set_live_decode_callbacks(void *user,
    void *(*create)(void *user, unsigned w, unsigned h),
    int (*push)(void *user, void *handle, const unsigned char *data, unsigned long len, unsigned long long pts_us),
    int (*latest)(void *user, void *handle, unsigned char *rgba, unsigned long capacity, unsigned long long *pts_us),
    void (*destroy)(void *user, void *handle));
// Playing a video file on a cue (bumper, sermon clip): extra reader functions beside the reader above (its open/next/close
// give the pictures, read_audio the sound). seek: position so the next `next` returns the picture at or just before at_us
// (decode from the keyframe before it, discard up to there). info: fill the file's facts. Both return 0, or <0 on error.
typedef struct {
    unsigned long long duration_us;
    unsigned width, height;   // upright size: what `next` delivers
    unsigned fps_num, fps_den;
    unsigned has_audio;       // 1 when there is a sound track
    unsigned rotation;        // 0/90/180/270, informational
} SnapEyeClipInfo;
void snapeye_studio_set_clip_reader_callbacks(void *user,
    int (*seek)(void *user, void *handle, unsigned long long at_us),
    int (*info)(void *user, void *handle, SnapEyeClipInfo *out));
// Sound for a mixer input such as "mic1": `count` mono float samples at 48 kHz. 1 accepted, 0 engine not running, -1 bad args.
int snapeye_studio_feed_audio(SnapEyeStudio *h, const char *input, const float *mono48k, unsigned long count);
// Stop the engine and free the host.
void snapeye_studio_free(SnapEyeStudio *h);

// ---- Slides (presentation mode): open a deck, draw slide N, stage info ----
#include <stddef.h>
#include <stdint.h>
typedef struct SeDeck SeDeck;
typedef struct { uint8_t *ptr; size_t len; } SeBuf;   // owned by Rust; free with se_buf_free; len 0 = failure
// A .pptx, a PDF, a saved deck (JSON with "slides") or {"titles":["One","Two"],"notes":["",""]}. NULL on error.
SeDeck *se_deck_load(const uint8_t *bytes, size_t len);
size_t  se_deck_count(const SeDeck *);
SeBuf   se_deck_render_png(const SeDeck *, size_t index, uint32_t w, uint32_t h);
// {"index":0,"count":3,"title":"..","next":"..|null","notes":"..","clicks":0}
SeBuf   se_deck_stage_json(const SeDeck *, size_t index);
// {"title":"..","origin":"..","aspect":1.77,"warnings":[".."],"report":[{"status":"preserved|approximated|dropped","area":"..","detail":".."}]}
SeBuf   se_deck_report_json(const SeDeck *);
SeBuf   se_last_error(void);   // UTF-8 message of the last failure on this thread
void    se_buf_free(SeBuf);
void    se_deck_free(SeDeck *);
#endif
