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
// Stop the engine and free the host.
void snapeye_studio_free(SnapEyeStudio *h);
#endif
