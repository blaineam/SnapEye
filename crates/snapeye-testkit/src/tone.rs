//! Play a sine tone on the default output device (WASAPI, shared mode), so audio
//! recording can be tested against a sound whose frequency and start time are known.

use windows::Win32::{
    Media::Audio::{
        eConsole, eRender, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED,
    },
    System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED},
};

/// Play `freq` Hz at moderate volume for `seconds`, then stop. Blocks until done.
pub fn play(freq: f32, seconds: f32) -> Result<(), String> {
    // SAFETY: COM/WASAPI calls with valid arguments, all out-pointers checked.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| format!("no audio output device: {e}"))?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| e.to_string())?;
        let mix = client.GetMixFormat().map_err(|e| e.to_string())?;
        let (rate, channels) = ((*mix).nSamplesPerSec as f32, (*mix).nChannels as usize);
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, mix, None)
            .map_err(|e| e.to_string())?;
        let capacity = client.GetBufferSize().map_err(|e| e.to_string())?;
        let render: IAudioRenderClient = client.GetService().map_err(|e| e.to_string())?;
        client.Start().map_err(|e| e.to_string())?;

        let total = (seconds * rate) as u64;
        let (mut written, step) = (0u64, std::f32::consts::TAU * freq / rate);
        while written < total {
            let padding = client.GetCurrentPadding().map_err(|e| e.to_string())?;
            let free = (capacity - padding) as u64;
            let n = free.min(total - written) as u32;
            if n > 0 {
                let data = render.GetBuffer(n).map_err(|e| e.to_string())? as *mut f32;
                for i in 0..n as u64 {
                    let v = 0.4 * ((written + i) as f32 * step).sin();
                    for c in 0..channels {
                        *data.add(i as usize * channels + c) = v;
                    }
                }
                render.ReleaseBuffer(n, 0).map_err(|e| e.to_string())?;
                written += u64::from(n);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Let what is queued finish playing before stopping.
        std::thread::sleep(std::time::Duration::from_millis(150));
        let _ = client.Stop();
    }
    Ok(())
}
