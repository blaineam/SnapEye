// C interface of the Studio engine host (crates/studio-host-ffi). Requests and replies are JSON text in the wire
// format of design/STUDIO-PROTOCOL.md.
#ifndef SNAPEYE_STUDIO_H
#define SNAPEYE_STUDIO_H
#include <stddef.h>   // size_t (the monitor callback)
#include <stdint.h>   // int32_t (set_entitlement) and the fixed-width types below
typedef struct SnapEyeStudio SnapEyeStudio;
// Start the engine. Either path may be NULL (recordings go to the temp folder; key bindings are not saved).
SnapEyeStudio *snapeye_studio_new(const char *recordings_dir, const char *keys_file);

// The app's monitor output: one block of the monitor bus (48 kHz, `frames` samples per side), called on the
// engine's thread about every 33 ms, silent blocks included. It must not block: copy the block and return.
typedef void (*SnapEyeMonitorFn)(void *user, const float *left, const float *right, size_t frames);
// As snapeye_studio_new, with a monitor output: channels then offer `monitor:<channel>`. Without it there is no
// monitor bus and no switch. `monitor` and `user` must stay valid until snapeye_studio_free returns.
SnapEyeStudio *snapeye_studio_new_monitored(const char *recordings_dir, const char *keys_file,
                                            SnapEyeMonitorFn monitor, void *user);
// One request against the engine. Returns NULL for NULL/invalid input; free the reply with snapeye_studio_string_free.
char *snapeye_studio_dispatch(SnapEyeStudio *h, const char *request);
// What the platform proved about the Studio subscription (design/studio-paid.md): JSON
// {"plan":"active"|"trial"|"free","expires_at":<unix seconds|null>,"source":"storekit"|"licensing"} or null.
// Returns 1 when read, 0 for NULL or text that is not a grant. dispatch can never grant a plan. Recording and
// going live are gated only after this has been called once (pass "null" for no subscription).
int32_t snapeye_studio_set_entitlement(SnapEyeStudio *h, const char *grant);
// Whether the app may start an output it runs itself (virtual camera or microphone, program monitor window, the
// program or slides on another display): NULL when it may, else the engine's refusal JSON
// {"ok":false,"code":"paid_feature","feature":"live","plan":...} (free with snapeye_studio_string_free). id/arg are
// the press that would start it: "vcam_on"/"true", "vmic_on"/"true", "monitor_on"/"true", "pres_output"/{"on":true}.
char *snapeye_studio_refusal(SnapEyeStudio *h, const char *id, const char *arg);
void snapeye_studio_string_free(char *s);
// Copy the newest program picture (RGBA, top row first) into out. Returns 1 and sets *width/*height when copied,
// 0 when there is none yet or out_len is too small, -1 for bad arguments. preview != 0 asks for the preview picture
// instead (produced only once asked for, so the first call returns 0).
int snapeye_studio_frame(SnapEyeStudio *h, int preview, unsigned *width, unsigned *height, unsigned char *out, unsigned long out_len);
// The size of the newest program (preview != 0: preview) picture without copying it: 1 and *width/*height set, 0 when there is none yet,
// -1 for bad arguments. A host whose snapeye_studio_frame answered 0 asks this to tell "no picture yet" from "my buffer is too small"
// (a picture above 1080p does not fit a 1080p buffer), then makes its buffer width * height * 4.
int snapeye_studio_frame_size(SnapEyeStudio *h, int preview, unsigned *width, unsigned *height);
// 1 while the autopilot is armed and wants the microphone.
int snapeye_studio_pilot_listening(SnapEyeStudio *h);
// Mono float samples for the autopilot at `rate` Hz.
void snapeye_studio_pilot_feed(SnapEyeStudio *h, const float *samples, unsigned long count, unsigned rate);
// Virtual camera: create the picture ring file at ring_path (the camera extension reads it) and feed it the program
// picture as BGRA. 1 on success, 0 on failure, -2 when the Studio plan refuses it (snapeye_studio_refusal).
// vcam_stop shows readers the no-signal card.
int snapeye_studio_vcam_start(SnapEyeStudio *h, const char *ring_path);
void snapeye_studio_vcam_stop(SnapEyeStudio *h);
// Virtual microphone: audio output device names as JSON (free with snapeye_studio_string_free); play the program
// sound into the named device (a virtual cable). macOS only; 1 on success, 0 on failure, -2 when the Studio plan
// refuses it. While it plays, mic_start moves it to another device (never refused; on failure the old one plays on).
char *snapeye_studio_mic_devices(void);
int snapeye_studio_mic_start(SnapEyeStudio *h, const char *device);
void snapeye_studio_mic_stop(SnapEyeStudio *h);
// Push a camera picture (RGBA, top row first) into a source registered with the source_add press. 1 accepted,
// 0 unknown source / engine not running / wrong length, -1 bad arguments.
int snapeye_studio_source_frame(SnapEyeStudio *h, const char *source_id, unsigned width, unsigned height, const unsigned char *rgba, unsigned long len);
// The same for a BGRA camera buffer with row padding: stride = bytes per row, opaque != 0 ignores alpha (BGRX).
int snapeye_studio_source_frame_bgra(SnapEyeStudio *h, const char *source_id, unsigned width, unsigned height, unsigned long stride, const unsigned char *bgra, int opaque);
// The same for a picture that arrives on its side: `rotation` is the degrees (0, 90, 180, 270) to turn it clockwise
// to stand it upright (WebRTC's RTCVideoFrame.rotation, a camera's reported orientation). The engine turns it.
int snapeye_studio_source_frame_bgra_rotated(SnapEyeStudio *h, const char *source_id, unsigned width, unsigned height, unsigned long stride, const unsigned char *bgra, int opaque, unsigned rotation);
// As the rotated function, saying how long before this call the picture was captured (`age_us` microseconds: the camera
// API's capture time against now). The engine places it in time by when it was captured and shows it when the sound of the
// same moment is mixed, so a picture and the sound made with it stay together in the program and the recording.
int snapeye_studio_source_frame_bgra_rotated_at(SnapEyeStudio *h, const char *source_id, unsigned width, unsigned height, unsigned long stride, const unsigned char *bgra, int opaque, unsigned rotation, unsigned long long age_us);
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
// Optional: the writer's own words for a failure. reason(user, handle, buf, cap) fills buf with at most cap bytes of UTF-8
// and returns the byte count (0 = nothing to say); it may be asked after finish, so keep the words, not the object.
// A write that returns 1 means "this picture was left out, the encoder is behind" (a gap in that file, counted and said at
// the end); any other non-zero answer fails the file.
void snapeye_studio_set_sink_reason_callback(void *user, unsigned long (*reason)(void *user, void *handle, char *buf, unsigned long cap));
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
// Live encoder for streaming (RTMP/SRT/WHIP): the app's VideoToolbox + AudioToolbox. create(w,h,fps,video_kbps,audio_kbps) ->
// handle (NULL on failure). push_video: one top-down BGRA picture (stride bytes per row) with its time in microseconds.
// push_audio: `frames` interleaved stereo float samples at 48 kHz starting at at_us. Both return 0, <0 on error. The engine
// calls next_packet until it returns 0: it fills `out` and writes the packet into buf (capacity bytes) and returns 1; 0 = none
// ready; -2 = capacity too small (set out->len to the size needed; called again with a bigger buffer); other <0 = error.
// Packet kinds: 1 = H.264 access unit, Annex B, parameter sets (SPS, PPS) in front of every keyframe, key = 1 on an IDR picture;
// 2 = one raw AAC-LC frame (no ADTS); 3 = the AAC AudioSpecificConfig, sent once before the first frame. No B-frames; a keyframe
// at least every 2 seconds. pts_us counts from the first picture (video) or the first sample (sound). finish flushes (the rest
// comes out of next_packet); destroy releases the handle. Pass NULL for any to clear.
typedef struct {
    unsigned kind;            // 1 video, 2 AAC frame, 3 AudioSpecificConfig
    unsigned key;             // 1 for a keyframe
    unsigned long long pts_us;
    unsigned long len;        // bytes written to buf (on -2: bytes needed)
} SnapEyeEncodedPacket;
// Whether this build may use NDI (0 = no). The sandboxed Mac App Store build passes 0, so the engine reports NDI as
// not available on this platform and no screen mentions it. Call before reading state. Default: allowed.
void snapeye_studio_set_ndi_allowed(int allowed);
void snapeye_studio_set_live_encode_callbacks(void *user,
    void *(*create)(void *user, unsigned w, unsigned h, unsigned fps, unsigned video_kbps, unsigned audio_kbps),
    int (*push_video)(void *user, void *handle, const unsigned char *bgra, unsigned long stride, unsigned w, unsigned h, unsigned long long pts_us),
    int (*push_audio)(void *user, void *handle, const float *samples, unsigned long frames, unsigned long long at_us),
    int (*next_packet)(void *user, void *handle, SnapEyeEncodedPacket *out, unsigned char *buf, unsigned long capacity),
    int (*finish)(void *user, void *handle),
    void (*destroy)(void *user, void *handle));
// Playing a video file on a cue (bumper, interview clip): extra reader functions beside the reader above (its open/next/close
// give the pictures, read_audio the sound). seek: position so the next `next` returns the picture at or just before at_us
// (decode from the keyframe before it, discard up to there). info: fill the file's facts. Both return 0, or <0 on error.
typedef struct {
    unsigned long long duration_us;
    unsigned width, height;   // upright size: what `next` delivers
    unsigned fps_num, fps_den;
    unsigned has_audio;       // 1 when there is a sound track
    unsigned rotation;        // 0/90/180/270, informational
} SnapEyeClipInfo;
/* Record the program file only (no file per camera/source): far fewer encoders at once, for a phone or a busy
 * test machine. Non-zero turns it on. SNAPEYE_STUDIO_LIGHT=1 in the environment does the same. Applies from the next
 * recording. */
void snapeye_studio_set_light_recording(int on);
void snapeye_studio_set_clip_reader_callbacks(void *user,
    int (*seek)(void *user, void *handle, unsigned long long at_us),
    int (*info)(void *user, void *handle, SnapEyeClipInfo *out));
// Sound for a mixer input such as "mic1": `count` mono float samples at 48 kHz. 1 accepted, 0 engine not running, -1 bad args.
int snapeye_studio_feed_audio(SnapEyeStudio *h, const char *input, const float *mono48k, unsigned long count);
// As snapeye_studio_feed_audio, saying how long before this call the first of the samples was captured (`age_us`
// microseconds: the hardware time of the buffer against now, plus the input's own latency). The host then keeps when the
// waiting sound was captured and makes the program's pictures wait as long as the sound takes to be mixed.
int snapeye_studio_feed_audio_at(SnapEyeStudio *h, const char *input, const float *mono48k, unsigned long count, unsigned long long age_us);
// The newest thumbnail (RGBA, top row first) of a source or scene asked for with thumbnails_watch; 1 = pixels written,
// 0 = none yet, -1 = bad arguments or the buffer is too small. The state item "thumbnails" says which versions changed.
int snapeye_studio_thumbnail(SnapEyeStudio *h, const char *id, unsigned *width, unsigned *height, unsigned char *out, unsigned long out_len);
// A designed title drawn for a live preview: request is the design_preview JSON (an overlay or a preset, fields,
// width, moment in|hold|out, at_ms, bg). RGBA, top row first. 1 = pixels written, -1 = bad request or small buffer.
// Needs no host.
int snapeye_studio_design_preview(const char *request, unsigned *width, unsigned *height, unsigned char *out, unsigned long out_len);
// Program and preview pictures (snapeye_studio_frame) up to this size; the default is a small copy. Zero restores it.
void snapeye_studio_set_view_size(unsigned width, unsigned height);
// Non-zero: always draw the program at the canvas size ("Preview at full quality"). Zero (default): draw it at the screen's size
// while nothing is recorded, streamed or sent. Never changes what is recorded or sent.
void snapeye_studio_set_full_preview(int on);
// "Mic delay" in milliseconds, -300 to 500 (clamped): the person's trim of where the microphones fall in the recording against the
// camera pictures. 0 (default) is the computed alignment; positive puts the sound later, negative earlier. Applies from the next
// buffer of sound.
void snapeye_studio_set_mic_delay_ms(int ms);
// The size the program is made at, and so what is recorded and streamed (3840 by 2160 is 4K); zero restores the project's
// own canvas. Takes effect when the engine next starts.
void snapeye_studio_set_output_size(unsigned width, unsigned height);
// 60 makes the program, its recording and every stream run at 60 pictures a second (anything else: the usual 30). Never the default.
// Takes effect when the engine next starts.
void snapeye_studio_set_program_fps(unsigned fps);
// For UI tests only: hosts made after this start on the engine's colour test rig (flat colour "cameras", three scenes,
// two microphones bound to nothing) even with a key file. A host with no key file (a test, a tool) always starts on it;
// a person's Studio (a key file, so its set-up is saved) starts blank: one empty scene and no channels.
void snapeye_studio_set_test_rig(int on);
// Stop the engine and free the host.
void snapeye_studio_free(SnapEyeStudio *h);

// ---- Slides (presentation mode): open a deck, draw slide N, stage info ----
#include <stddef.h>   // size_t (the monitor callback)
#include <stdint.h>   // int32_t (set_entitlement) and the fixed-width types below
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

// ---- The phone remote (TLS 1.3, pairing with Allow here, one credential per phone). The server does the security;
// the app answers. Strings returned are freed with snapeye_studio_string_free.
#include <stdint.h>
typedef struct SnapEyeRemote SnapEyeRemote;
// what is "state", "press" ({"id"}) or "studio" (a Studio request); answer with snapeye_remote_reply from inside the
// call: the /api/state object, {"ok":true} or {"ok":false,"error"}, or the Studio reply. Called on server threads.
typedef void (*SnapEyeRemoteHandler)(void *user, const char *what, const char *body, void *reply_to);
void snapeye_remote_reply(void *reply_to, const char *json);
// The handler can still run after snapeye_remote_stop returns (a request in flight). Keep `user` alive until
// release(user) is called: exactly once, also when start fails. release may be NULL if user is never freed.
typedef void (*SnapEyeRemoteRelease)(void *user);
// NULL on failure: see snapeye_remote_last_error. local_name (may be NULL) is offered to phones as <name>.local.
SnapEyeRemote *snapeye_remote_start(const char *config_dir, const char *computer_name, const char *local_name,
                                    uint16_t port, SnapEyeRemoteHandler handler, SnapEyeRemoteRelease release,
                                    void *user);
char *snapeye_remote_last_error(void);
void snapeye_remote_stop(SnapEyeRemote *r);
// When it will not start because the saved key or phone list is damaged: remove both. 1 on success.
int32_t snapeye_remote_forget(const char *config_dir);
char *snapeye_remote_pair_code(SnapEyeRemote *r);   // {"link","qr_svg","expires_in"} or {"error"}; a new code each call
void snapeye_remote_cancel_code(SnapEyeRemote *r);
char *snapeye_remote_pending(SnapEyeRemote *r);     // {"name","number"} or null
// number: the one your prompt showed, so a phone that took its place is not the one allowed.
void snapeye_remote_answer(SnapEyeRemote *r, const char *number, int32_t allow);
int32_t snapeye_remote_reused(SnapEyeRemote *r);    // 1 once if a used code was tried again
char *snapeye_remote_devices(SnapEyeRemote *r);     // [{"id","name","paired_at","last_used"}] (unix seconds)
// 1, or 0 with the reason in snapeye_remote_last_error: show it (a removal not saved returns after a restart).
int32_t snapeye_remote_revoke(SnapEyeRemote *r, const char *device_id);
int32_t snapeye_remote_remove_all(SnapEyeRemote *r);
int32_t snapeye_remote_reset(SnapEyeRemote *r);     // a new key for this computer, and no paired phones

// ---- The paid Studio plan of the download Mac build (macOS slice only; the App Store build uses StoreKit) ----
// The licensing service's signed licence, verified offline (crates/snapeye-licence). Replies are JSON text freed with
// snapeye_studio_string_free. The calls that say "blocks" use the network: never on the main thread.
typedef struct SnapEyeLicence SnapEyeLicence;
typedef void (*SnapEyeLicenceApplyFn)(void *user, const char *grant_json);   // any thread; "null" for no plan
SnapEyeLicence *snapeye_licence_new(const char *app, const char *store_path, SnapEyeLicenceApplyFn apply, void *user);
void snapeye_licence_start(SnapEyeLicence *l);        // apply gets the proven grant now (even "null") and on every change
void snapeye_licence_free(SnapEyeLicence *l);
char *snapeye_licence_plans(SnapEyeLicence *l);       // blocks: {"plans":[{"id","period","price","trial_days"}]} | {"error"}
char *snapeye_licence_checkout(SnapEyeLicence *l, const char *plan);   // blocks: {"url"} (a Stripe page) | {"error"}
char *snapeye_licence_claim_pending(SnapEyeLicence *l);                // blocks: {"outcome":"active|pending|nothing|invalid|offline"}
char *snapeye_licence_restore(SnapEyeLicence *l, const char *input);   // blocks: key, sign-in code, or NULL to re-check
int32_t snapeye_licence_has_pending(SnapEyeLicence *l);
char *snapeye_licence_manage_url(void);

#endif

// ---- Screens: a native shell registers a display it can reach (see design/STUDIO-PROTOCOL.md "Screens") ----
// present: draw one picture, rgba = w*h*4 bytes, straight alpha, top row first, valid only during the call;
// return 0 when shown, non-zero when the screen is gone. identify: flash (on=1) or stop (on=0) the screen's
// own number. Both may be called from any thread. kind: "display", "ndi", "cast" or "browser"; content:
// "slides" (audience), "stage" or "key". Returns 0, else se_last_error.
typedef int32_t (*SePresentFn)(void *user, uint32_t w, uint32_t h, const uint8_t *rgba, uint64_t seq);
typedef void (*SeIdentifyFn)(void *user, int32_t on);
int32_t se_screen_register(const char *id, const char *name, const char *kind, const char *content,
                           uint32_t w, uint32_t h, void *user, SePresentFn present, SeIdentifyFn identify);
void se_screen_resize(const char *id, uint32_t w, uint32_t h);   // the next picture is drawn at the new size
void se_screen_unregister(const char *id);                        // after it returns, `user` may be freed

