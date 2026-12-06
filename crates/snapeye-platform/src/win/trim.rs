//! Trimming a recorded MP4 with Media Foundation.
//!
//! A cut that starts on a keyframe copies the compressed video and audio as they are (the source
//! reader hands out undecoded samples and the sink writer is given the same type back, so nothing
//! is decoded). Any other start decodes from the keyframe before it, drops the pictures before the
//! start, and encodes the rest again; audio is copied either way. Both shift time so the new file
//! starts at zero, keeping picture and sound together.

use snapeye_core::{
    recording::auto_bitrate_kbps,
    trim::{Method, TrimPlan, VideoInfo},
    Error, Result,
};
use std::path::Path;
use windows::{
    core::{GUID, PCWSTR},
    Win32::{
        Media::MediaFoundation::{
            IMFMediaType, IMFSample, IMFSourceReader, MFCreateAttributes, MFCreateMediaType,
            MFCreateSinkWriterFromURL, MFCreateSourceReaderFromURL, MFMediaType_Audio,
            MFMediaType_Video, MFSampleExtension_CleanPoint, MFShutdown, MFStartup,
            MFVideoFormat_H264, MFVideoFormat_NV12, MFVideoFormat_RGB32,
            MFVideoInterlace_Progressive, MFSTARTUP_FULL, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE,
            MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
            MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
            MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_DISABLE_THROTTLING,
            MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_VERSION,
        },
        System::{
            Com::{
                CoInitializeEx,
                StructuredStorage::{PROPVARIANT, PROPVARIANT_0_0_0},
                COINIT_MULTITHREADED,
            },
            Variant::VT_I8,
        },
    },
};

const ALL_STREAMS: u32 = 0xFFFF_FFFE; // also "any stream" when reading
const HNS_PER_US: i64 = 10;

fn be(e: windows::core::Error) -> Error {
    Error::Backend(format!("video trim failed: {e}"))
}

struct Mf;

impl Mf {
    fn start() -> Result<Mf> {
        // SAFETY: COM and Media Foundation start-up on this thread; paired with MFShutdown in Drop.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(be)?;
        }
        Ok(Mf)
    }
}

impl Drop for Mf {
    fn drop(&mut self) {
        // SAFETY: balances the MFStartup in `start`.
        unsafe {
            let _ = MFShutdown();
        }
    }
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

fn open(path: &Path, processing: bool) -> Result<IMFSourceReader> {
    let w = wide(path);
    // SAFETY: valid NUL-terminated path and attribute store.
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2).map_err(be)?;
        if let Some(a) = &attrs {
            a.SetUINT32(
                &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
                u32::from(processing),
            )
            .map_err(be)?;
        }
        MFCreateSourceReaderFromURL(PCWSTR(w.as_ptr()), attrs.as_ref())
            .map_err(|e| Error::Backend(format!("could not open {}: {e}", path.display())))
    }
}

struct Stream {
    index: u32,
    video: bool,
    native: IMFMediaType,
}

/// The audio and video streams of the file, in reader order.
fn streams(reader: &IMFSourceReader) -> Vec<Stream> {
    let mut out = Vec::new();
    for index in 0..32u32 {
        // SAFETY: plain query; an invalid index returns an error, which ends the loop.
        let Ok(native) = (unsafe { reader.GetNativeMediaType(index, 0) }) else {
            break;
        };
        // SAFETY: reading a GUID attribute.
        let major = unsafe { native.GetGUID(&MF_MT_MAJOR_TYPE) }.unwrap_or(GUID::zeroed());
        if major == MFMediaType_Video || major == MFMediaType_Audio {
            out.push(Stream {
                index,
                video: major == MFMediaType_Video,
                native,
            });
        }
    }
    out
}

fn unpack(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, v as u32)
}

fn pack(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

/// What the file holds: size, frame rate, length, where its keyframes are, audio tracks.
pub fn inspect(path: &Path) -> Result<VideoInfo> {
    let _mf = Mf::start()?;
    let reader = open(path, false)?;
    let all = streams(&reader);
    let video = all
        .iter()
        .find(|s| s.video)
        .ok_or_else(|| Error::Backend("that file has no video".into()))?;
    // SAFETY: attribute reads and a read loop on a reader we own.
    unsafe {
        let (w, h) = unpack(video.native.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
        let (mut num, mut den) = unpack(video.native.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
        if num == 0 || den == 0 {
            (num, den) = (30, 1);
        }
        reader.SetStreamSelection(ALL_STREAMS, false).map_err(be)?;
        reader.SetStreamSelection(video.index, true).map_err(be)?;
        let mut keyframes = Vec::new();
        let mut end_hns = 0i64;
        loop {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample = None;
            reader
                .ReadSample(
                    video.index,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
                .map_err(be)?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            if sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0 {
                keyframes.push((ts / HNS_PER_US) as u64);
            }
            let dur = sample
                .GetSampleDuration()
                .unwrap_or(10_000_000 * i64::from(den) / i64::from(num));
            end_hns = end_hns.max(ts + dur);
        }
        Ok(VideoInfo {
            duration_us: (end_hns / HNS_PER_US).max(0) as u64,
            fps_num: num,
            fps_den: den,
            keyframes_us: keyframes,
            width: w,
            height: h,
            audio_tracks: all.iter().filter(|s| !s.video).count() as u32,
        })
    }
}

fn seek(reader: &IMFSourceReader, hns: i64) -> Result<()> {
    let mut pv = PROPVARIANT::default();
    // SAFETY: filling in a VT_I8 variant by hand; it holds no pointers, so nothing needs clearing.
    unsafe {
        let inner = &mut *pv.Anonymous.Anonymous;
        inner.vt = VT_I8;
        inner.Anonymous = PROPVARIANT_0_0_0 { hVal: hns };
        reader.SetCurrentPosition(&GUID::zeroed(), &pv).map_err(be)
    }
}

/// Write `plan`'s part of `src` to `dst`.
pub fn trim(src: &Path, dst: &Path, plan: &TrimPlan) -> Result<()> {
    let _mf = Mf::start()?;
    let result = run(src, dst, plan);
    if result.is_err() {
        let _ = std::fs::remove_file(dst);
    }
    result
}

fn run(src: &Path, dst: &Path, plan: &TrimPlan) -> Result<()> {
    let reencode = plan.method == Method::Reencode;
    let reader = open(src, reencode)?;
    let all = streams(&reader);
    if !all.iter().any(|s| s.video) {
        return Err(Error::Backend("that file has no video".into()));
    }
    let (start, end) = (
        plan.start_us as i64 * HNS_PER_US,
        plan.end_us as i64 * HNS_PER_US,
    );
    let w = wide(dst);
    // SAFETY: Media Foundation calls on objects created here; out-parameters are valid.
    unsafe {
        reader.SetStreamSelection(ALL_STREAMS, false).map_err(be)?;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2).map_err(be)?;
        let attrs = attrs.ok_or_else(|| Error::Backend("no attributes".into()))?;
        attrs
            .SetUINT32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                u32::from(reencode),
            )
            .map_err(be)?;
        attrs
            .SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)
            .map_err(be)?;
        let writer = MFCreateSinkWriterFromURL(PCWSTR(w.as_ptr()), None, &attrs)
            .map_err(|e| Error::Backend(format!("could not create {}: {e}", dst.display())))?;

        let mut out_index = Vec::new(); // reader stream index -> writer stream index
        for s in &all {
            reader.SetStreamSelection(s.index, true).map_err(be)?;
            let (output, input) = if s.video && reencode {
                let raw: IMFMediaType = MFCreateMediaType().map_err(be)?;
                raw.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                    .map_err(be)?;
                raw.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
                    .map_err(be)?;
                reader
                    .SetCurrentMediaType(s.index, None, &raw)
                    .map_err(|e| Error::Backend(format!("this video can't be decoded: {e}")))?;
                let cur = reader.GetCurrentMediaType(s.index).map_err(be)?;
                let size = cur.GetUINT64(&MF_MT_FRAME_SIZE).map_err(be)?;
                let rate = s.native.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(pack(30, 1));
                let (fw, fh) = unpack(size);
                let (fn_, fd) = unpack(rate);
                let kbps = auto_bitrate_kbps(fw, fh, (fn_ / fd.max(1)).max(1));
                let out: IMFMediaType = MFCreateMediaType().map_err(be)?;
                out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                    .map_err(be)?;
                out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                    .map_err(be)?;
                out.SetUINT32(&MF_MT_AVG_BITRATE, kbps * 1000).map_err(be)?;
                out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                    .map_err(be)?;
                out.SetUINT64(&MF_MT_FRAME_SIZE, size).map_err(be)?;
                out.SetUINT64(&MF_MT_FRAME_RATE, rate).map_err(be)?;
                out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
                    .map_err(be)?;
                out.SetUINT32(&MF_MT_MPEG2_PROFILE, 100).map_err(be)?;
                (out, cur)
            } else {
                (s.native.clone(), s.native.clone())
            };
            let idx = writer.AddStream(&output).map_err(be)?;
            writer.SetInputMediaType(idx, &input, None).map_err(be)?;
            out_index.push((s.index, idx));
        }
        writer.BeginWriting().map_err(be)?;
        if start > 0 {
            seek(&reader, start)?;
        }

        let mut open_streams = out_index.len();
        let mut done = vec![false; out_index.len()];
        let is_video: Vec<bool> = out_index
            .iter()
            .map(|(r, _)| all.iter().any(|s| s.index == *r && s.video))
            .collect();
        // The new file starts at the first picture actually kept, which can be a little after the
        // requested start when the recorder's frames don't sit on an exact grid. Sound that
        // arrives before the first picture is held back until that time is known.
        let mut base: Option<i64> = None;
        let mut pending: Vec<(usize, i64, IMFSample)> = Vec::new();
        let write = |k: usize, ts: i64, base: i64, sample: &IMFSample| -> Result<()> {
            if ts < base {
                return Ok(());
            }
            sample.SetSampleTime(ts - base).map_err(be)?;
            writer.WriteSample(out_index[k].1, sample).map_err(be)
        };
        while open_streams > 0 {
            let (mut actual, mut flags, mut ts) = (0u32, 0u32, 0i64);
            let mut sample = None;
            reader
                .ReadSample(
                    ALL_STREAMS,
                    0,
                    Some(&mut actual),
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
                .map_err(be)?;
            let Some(k) = out_index.iter().position(|(r, _)| *r == actual) else {
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
                continue;
            };
            if done[k] {
                continue;
            }
            let ended = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
            let past = sample.is_some() && ts >= end;
            if ended || past {
                done[k] = true;
                open_streams -= 1;
                let _ = reader.SetStreamSelection(actual, false);
                continue;
            }
            let Some(sample) = sample else { continue };
            if ts < start {
                continue;
            }
            if is_video[k] && base.is_none() {
                base = Some(ts);
                for (k2, ts2, s2) in pending.drain(..) {
                    write(k2, ts2, ts, &s2)?;
                }
            }
            match base {
                Some(b) => write(k, ts, b, &sample)?,
                None => pending.push((k, ts, sample)),
            }
        }
        for (k, ts, sample) in pending.drain(..) {
            write(k, ts, base.unwrap_or(start), &sample)?;
        }
        writer.Finalize().map_err(be)?;
    }
    Ok(())
}

/// The picture shown at `time_us` (the frame at or just before it), at full size.
pub fn extract_frame(path: &Path, time_us: u64) -> Result<snapeye_core::Frame> {
    let _mf = Mf::start()?;
    const FIRST_VIDEO: u32 = 0xFFFF_FFFC;
    let reader = open(path, true)?;
    // SAFETY: Media Foundation calls on objects created here; out-parameters are valid, and the
    // locked buffer is only read within the length it reports.
    unsafe {
        reader.SetStreamSelection(ALL_STREAMS, false).map_err(be)?;
        reader.SetStreamSelection(FIRST_VIDEO, true).map_err(be)?;
        let raw: IMFMediaType = MFCreateMediaType().map_err(be)?;
        raw.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(be)?;
        raw.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(be)?;
        reader
            .SetCurrentMediaType(FIRST_VIDEO, None, &raw)
            .map_err(|e| Error::Backend(format!("this video can't be decoded: {e}")))?;
        let cur = reader.GetCurrentMediaType(FIRST_VIDEO).map_err(be)?;
        let (w, h) = unpack(cur.GetUINT64(&MF_MT_FRAME_SIZE).map_err(be)?);
        let stride = cur
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map_or(w as i32 * 4, |v| v as i32);
        let target = time_us as i64 * HNS_PER_US;
        if target > 0 {
            seek(&reader, target)?;
        }
        // Decoding starts at the keyframe before the moment: keep the last picture at or before it.
        let mut best: Option<IMFSample> = None;
        loop {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample = None;
            reader
                .ReadSample(
                    FIRST_VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
                .map_err(be)?;
            if let Some(s) = sample {
                best = Some(s);
                if ts + 10_000 >= target {
                    break;
                }
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        let sample =
            best.ok_or_else(|| Error::Backend("there is no picture at that moment".into()))?;
        let buffer = sample.ConvertToContiguousBuffer().map_err(be)?;
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
        buffer.Lock(&mut ptr, None, Some(&mut len)).map_err(be)?;
        let row = stride.unsigned_abs() as usize;
        let (wu, hu) = (w as usize, h as usize);
        let result = if row < wu * 4 || (len as usize) < row * hu {
            Err(Error::Backend(
                "the decoded picture is smaller than expected".into(),
            ))
        } else {
            // SAFETY: `ptr` is valid for `len` bytes while the buffer is locked.
            let src = std::slice::from_raw_parts(ptr, len as usize);
            let mut data = Vec::with_capacity(wu * hu * 4);
            for y in 0..hu {
                // A negative stride means the rows are stored bottom first.
                let r = if stride < 0 { hu - 1 - y } else { y };
                for px in src[r * row..r * row + wu * 4].as_chunks::<4>().0 {
                    data.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
            }
            Ok(snapeye_core::Frame {
                width: w,
                height: h,
                format: snapeye_core::PixelFormat::Bgra8,
                stride: wu * 4,
                data,
                pts_us: time_us,
            })
        };
        let _ = buffer.Unlock();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Media::MediaFoundation::{MFCreateMemoryBuffer, MFCreateSample};

    /// 2 s at 30 fps, 320x240: red for the first second and blue for the second, with a green
    /// square in the top left corner so an upside-down picture is caught.
    fn write_clip(path: &Path) -> Result<()> {
        let _mf = Mf::start()?;
        let name = wide(path);
        // SAFETY: Media Foundation calls on objects created here; the buffer is filled only
        // while locked and within its length.
        unsafe {
            let writer =
                MFCreateSinkWriterFromURL(PCWSTR(name.as_ptr()), None, None).map_err(be)?;
            let kind = |subtype: &GUID| -> Result<IMFMediaType> {
                let t: IMFMediaType = MFCreateMediaType().map_err(be)?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                    .map_err(be)?;
                t.SetGUID(&MF_MT_SUBTYPE, subtype).map_err(be)?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                    .map_err(be)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, pack(320, 240)).map_err(be)?;
                t.SetUINT64(&MF_MT_FRAME_RATE, pack(30, 1)).map_err(be)?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
                    .map_err(be)?;
                Ok(t)
            };
            let out = kind(&MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, 2_000_000).map_err(be)?;
            let stream = writer.AddStream(&out).map_err(be)?;
            let input = kind(&MFVideoFormat_RGB32)?;
            input
                .SetUINT32(&MF_MT_DEFAULT_STRIDE, 320 * 4)
                .map_err(be)?;
            writer.SetInputMediaType(stream, &input, None).map_err(be)?;
            writer.BeginWriting().map_err(be)?;
            let len = 320 * 240 * 4;
            for i in 0..60i64 {
                let buffer = MFCreateMemoryBuffer(len as u32).map_err(be)?;
                let mut ptr = std::ptr::null_mut();
                buffer.Lock(&mut ptr, None, None).map_err(be)?;
                let pixels = std::slice::from_raw_parts_mut(ptr, len);
                for y in 0..240 {
                    for x in 0..320 {
                        let bgra: [u8; 4] = if x < 60 && y < 60 {
                            [0, 220, 0, 255]
                        } else if i < 30 {
                            [0, 0, 220, 255]
                        } else {
                            [220, 0, 0, 255]
                        };
                        pixels[(y * 320 + x) * 4..][..4].copy_from_slice(&bgra);
                    }
                }
                buffer.Unlock().map_err(be)?;
                buffer.SetCurrentLength(len as u32).map_err(be)?;
                let sample = MFCreateSample().map_err(be)?;
                sample.AddBuffer(&buffer).map_err(be)?;
                sample.SetSampleTime(i * 333_333).map_err(be)?;
                sample.SetSampleDuration(333_333).map_err(be)?;
                writer.WriteSample(stream, &sample).map_err(be)?;
            }
            writer.Finalize().map_err(be)
        }
    }

    #[test]
    fn a_frame_is_taken_at_the_asked_time_the_right_way_up() {
        let dir = std::env::temp_dir().join(format!("snapeye-still-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        write_clip(&clip).unwrap();
        for (time_us, first_half) in [(0, true), (500_000, true), (1_500_000, false)] {
            let f = extract_frame(&clip, time_us).unwrap();
            assert_eq!((f.width, f.height), (320, 240));
            // (red, green, blue) of one pixel of the BGRA frame.
            let rgb = |x: usize, y: usize| {
                let o = y * f.stride + x * 4;
                (f.data[o + 2], f.data[o + 1], f.data[o])
            };
            let (r, _, b) = rgb(160, 120);
            if first_half {
                assert!(r > 170 && b < 90, "at {time_us} us wanted red, got {r} {b}");
            } else {
                assert!(
                    b > 170 && r < 90,
                    "at {time_us} us wanted blue, got {r} {b}"
                );
            }
            let (r, g, b) = rgb(30, 30);
            assert!(
                g > 150 && r < 110 && b < 110,
                "the green corner is not top left: {r} {g} {b}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
