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
// Stop the engine and free the host.
void snapeye_studio_free(SnapEyeStudio *h);
#endif
