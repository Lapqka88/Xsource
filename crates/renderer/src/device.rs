//! The Vulkan extensions must be requested before wgpu owns the device.
//! Passing a device created without those extensions never enables NGX.
use super::*;
pub struct GraphicsDevice {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: Device,
    pub queue: Queue,
    pub ngx: bool,
}

impl GraphicsDevice {
    pub async fn create() -> Result<Self> {
        let desc = wgpu::InstanceDescriptor::new_without_display_handle().with_env();
        #[cfg(feature = "dlss")]
        if desc.backends.contains(wgpu::Backends::VULKAN) {
            match Self::vulkan(&desc).await {
                Ok(gpu) => return Ok(gpu),
                Err(e) => {
                    eprintln!("DLSS недоступен ({e}). Используется стандартный выбор адаптера.")
                }
            }
        }
        let instance = wgpu::Instance::new(desc);
        let adapter = instance.request_adapter(&Self::preference()).await?;
        let (device, queue) = adapter.request_device(&device_descriptor(&adapter)).await?;
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            ngx: false,
        })
    }

    fn preference() -> wgpu::RequestAdapterOptions<'static, 'static> {
        wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }
    }

    #[cfg(feature = "dlss")]
    async fn vulkan(desc: &wgpu::InstanceDescriptor) -> Result<Self> {
        let mut support = dlss_wgpu::FeatureSupport::default();
        let instance = dlss_wgpu::create_instance(PROJECT, desc, &mut support)?;
        let adapter = instance.request_adapter(&Self::preference()).await?;
        anyhow::ensure!(
            adapter.get_info().vendor == 0x10de,
            "выбран другой производитель GPU"
        );
        let desc = device_descriptor(&adapter);
        let (device, queue) =
            dlss_wgpu::request_device(PROJECT, &adapter, &desc, &mut support, None)?;
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            ngx: support.super_resolution_supported,
        })
    }
}

// Stable identifier of this engine's local NGX integration.
#[cfg(feature = "dlss")]
pub(crate) const PROJECT: uuid::Uuid = uuid::uuid!("5957897b-bdd5-4af4-9112-fe2130e9d4e6");
