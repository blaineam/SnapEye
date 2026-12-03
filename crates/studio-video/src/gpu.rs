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

    async fn new_async(prefer: Prefer) -> Result<Arc<Gpu>, GpuError> {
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
    match Gpu::new(Prefer::Software) {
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
