//! The GPU device. One wgpu device serves the whole Studio engine; Metal, Vulkan and Direct3D 12
//! all run the same shader.

use std::sync::Arc;

#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    #[error("no graphics adapter is available: {0}")]
    NoAdapter(String),
    #[error("the graphics device could not be created: {0}")]
    Device(String),
}

/// What kind of adapter to ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prefer {
    /// A real GPU if there is one, otherwise whatever there is (software included).
    Fastest,
    /// A software adapter (lavapipe, WARP) so results do not depend on the GPU in the machine.
    /// Falls back to any adapter when the platform has no software one (Metal).
    Software,
}

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_name: String,
    pub software: bool,
}

impl Gpu {
    pub fn new(prefer: Prefer) -> Result<Arc<Gpu>, GpuError> {
        pollster::block_on(Self::new_async(prefer))
    }

    /// The process's one device for this kind of adapter, made on first use and kept until the
    /// process ends. Several devices on a software adapter (WARP, lavapipe) in one process, made
    /// or dropped at the same time, have crashed the process; engines and tests that can share
    /// should call this instead of [`Gpu::new`].
    pub fn shared(prefer: Prefer) -> Result<Arc<Gpu>, GpuError> {
        use std::sync::Mutex;
        static FASTEST: Mutex<Option<Arc<Gpu>>> = Mutex::new(None);
        static SOFTWARE: Mutex<Option<Arc<Gpu>>> = Mutex::new(None);
        let slot = match prefer {
            Prefer::Fastest => &FASTEST,
            Prefer::Software => &SOFTWARE,
        };
        // The lock is held while the device is made, so parallel callers wait for one device.
        let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(gpu) = g.as_ref() {
            return Ok(gpu.clone());
        }
        let gpu = Gpu::new(prefer)?;
        *g = Some(gpu.clone());
        Ok(gpu)
    }

    async fn new_async(prefer: Prefer) -> Result<Arc<Gpu>, GpuError> {
        install_crash_trace_if_asked();
        let prefer = effective_prefer(prefer);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let mut adapter = None;
        let mut last = String::from("none found");
        if prefer == Prefer::Software {
            match instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    force_fallback_adapter: true,
                    ..Default::default()
                })
                .await
            {
                Ok(a) => adapter = Some(a),
                Err(e) => last = e.to_string(),
            }
        }
        if adapter.is_none() {
            match instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
            {
                Ok(a) => adapter = Some(a),
                Err(e) => last = e.to_string(),
            }
        }
        let adapter = adapter.ok_or(GpuError::NoAdapter(last))?;
        let info = adapter.get_info();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("studio-video"),
                required_limits: device_limits(&adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| GpuError::Device(e.to_string()))?;
        Ok(Arc::new(Gpu {
            device,
            queue,
            adapter_name: info.name,
            software: info.device_type == wgpu::DeviceType::Cpu,
        }))
    }
}

/// For tests: a software adapter when the machine has one, otherwise any. `None` means the
/// machine has no graphics at all; the tests then skip, unless `STUDIO_REQUIRE_GPU=1` (set in the
/// CI jobs that install a software driver), in which case this panics so a broken runner cannot
/// make the suite quietly pass.
pub fn gpu_for_tests() -> Option<Arc<Gpu>> {
    match Gpu::shared(Prefer::Software) {
        Ok(g) => Some(g),
        Err(e) => {
            if std::env::var("STUDIO_REQUIRE_GPU").is_ok_and(|v| v == "1") {
                panic!("STUDIO_REQUIRE_GPU=1 but there is no graphics adapter: {e}");
            }
            eprintln!("skipping: {e}");
            None
        }
    }
}

/// The limits to ask the device for: wgpu's defaults, but never better than the adapter offers.
/// Some adapters (the iOS simulator's Metal allows 15 inter-stage variables where the default
/// asks 16) refuse a device whose requested limits exceed theirs; the engine's one shader needs
/// far less than any of them.
pub fn device_limits(adapter: &wgpu::Limits) -> wgpu::Limits {
    wgpu::Limits::default().or_worse_values_from(adapter)
}

/// On Windows, with `STUDIO_CRASH_TRACE=1` (or `CI` set), print where an access violation
/// happened and the stack before the process dies. Called when the first device is made, and
/// harmless elsewhere.
pub fn install_crash_trace_if_asked() {
    #[cfg(windows)]
    if std::env::var_os("STUDIO_CRASH_TRACE").is_some() || std::env::var_os("CI").is_some() {
        snapeye_platform::crash_trace::install();
    }
}

/// What to ask for, after the machine's policy. `STUDIO_GPU=software` always asks for the
/// software adapter and `STUDIO_GPU=hardware` never overrides. Otherwise, on a Windows CI runner
/// (GitHub sets `CI`), the "fastest" adapter is the software one: hosted runners expose a virtual
/// display adapter whose Direct3D 12 device creation has crashed the whole process (an access
/// violation, which cannot be caught), while WARP works. `studio-gpu-smoke` tells which adapters
/// work on a machine.
pub fn effective_prefer(prefer: Prefer) -> Prefer {
    let setting = std::env::var("STUDIO_GPU")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let ci_windows = cfg!(windows) && std::env::var_os("CI").is_some();
    policy(prefer, &setting, ci_windows)
}

fn policy(prefer: Prefer, setting: &str, ci_windows: bool) -> Prefer {
    match (prefer, setting) {
        (_, "hardware") => prefer,
        (Prefer::Fastest, "software") => Prefer::Software,
        (Prefer::Fastest, _) if ci_windows => Prefer::Software,
        _ => prefer,
    }
}

/// Every adapter wgpu can see, without creating a device on any: (index, name, backend, type).
pub fn list_adapters() -> Vec<(usize, String, String, String)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()))
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let info = a.get_info();
            (
                i,
                info.name,
                format!("{:?}", info.backend),
                format!("{:?}", info.device_type),
            )
        })
        .collect()
}

/// Make a device on the adapter at `index` (as listed by [`list_adapters`]) and run one command
/// through it. For the smoke test, which runs this in a child process per adapter.
pub fn try_adapter(index: usize) -> Result<String, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let a = adapters.get(index).ok_or("no such adapter")?;
    let (device, queue) = pollster::block_on(a.request_device(&wgpu::DeviceDescriptor {
        label: Some("studio-gpu-smoke"),
        required_limits: device_limits(&a.limits()),
        ..Default::default()
    }))
    .map_err(|e| e.to_string())?;
    let enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    queue.submit(Some(enc.finish()));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    Ok(a.get_info().name)
}

/// For a test whose whole point needs the graphics device: the device, or a loud failure. Unlike
/// [`gpu_for_tests`] a machine with no adapter does not make the test pass by returning early;
/// it fails, unless `STUDIO_ALLOW_NO_GPU=1` says so on purpose (and then `None` comes back, and
/// the test's own output says it did not run).
pub fn gpu_required_for_tests() -> Option<Arc<Gpu>> {
    match Gpu::shared(Prefer::Software) {
        Ok(g) => Some(g),
        Err(e) => {
            if std::env::var("STUDIO_ALLOW_NO_GPU").is_ok_and(|v| v == "1") {
                eprintln!("NOT RUN (STUDIO_ALLOW_NO_GPU=1): no graphics adapter: {e}");
                None
            } else {
                panic!("this test needs a graphics adapter and found none ({e}); set STUDIO_ALLOW_NO_GPU=1 to accept that knowingly");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{device_limits, policy, Prefer};

    #[test]
    fn the_adapter_policy_prefers_software_on_windows_ci_unless_told_otherwise() {
        use Prefer::{Fastest, Software};
        assert_eq!(
            policy(Fastest, "", false),
            Fastest,
            "normal machines keep the fastest adapter"
        );
        assert_eq!(
            policy(Fastest, "", true),
            Software,
            "a Windows CI runner uses WARP"
        );
        assert_eq!(
            policy(Fastest, "hardware", true),
            Fastest,
            "unless asked for hardware"
        );
        assert_eq!(
            policy(Fastest, "software", false),
            Software,
            "or asked for software"
        );
        assert_eq!(
            policy(Software, "hardware", true),
            Software,
            "software stays software"
        );
    }

    #[test]
    fn requested_limits_never_exceed_the_adapters() {
        let defaults = wgpu::Limits::default();
        let mut sim = defaults.clone();
        sim.max_inter_stage_shader_variables = 15;
        sim.max_texture_dimension_2d = 4096;
        let asked = device_limits(&sim);
        assert_eq!(asked.max_inter_stage_shader_variables, 15);
        assert_eq!(asked.max_texture_dimension_2d, 4096);
        // An adapter better than the defaults still gets the defaults, not more.
        let mut big = defaults.clone();
        big.max_texture_dimension_2d = 32768;
        assert_eq!(
            device_limits(&big).max_texture_dimension_2d,
            defaults.max_texture_dimension_2d
        );
        // The engine's own needs (a 4K canvas) fit under a simulator-class adapter.
        assert!(device_limits(&sim).max_texture_dimension_2d >= 4096);
    }
}
