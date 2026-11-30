use std::sync::{Arc, Mutex};

use neocari::assets::DecodedTexture;
use neocari::moc3::Moc3DrawableMesh;

use crate::ffi::NativeWindow;
use crate::vulkan::{Model, Painter};

pub enum VulkanInitError {
    Unsupported(String),
    Failed(String),
}

pub struct VulkanSurface {
    model: Option<Model>,
    painter: Painter,
    surface: Option<wgpu::Surface<'static>>,
    instance: wgpu::Instance,
    window: Arc<NativeWindow>,
    config: wgpu::SurfaceConfiguration,
    needs_configure: bool,
    device_error: Arc<Mutex<Option<String>>>,
}

impl VulkanSurface {
    pub fn create(window: Arc<NativeWindow>) -> Result<Self, VulkanInitError> {
        use VulkanInitError::{Failed, Unsupported};

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        if pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN)).is_empty() {
            return Err(Unsupported("未发现可用的 Vulkan 适配器".into()));
        }
        let surface = create_surface(&instance, &window).map_err(Failed)?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|error| {
            Unsupported(format!(
                "设备的 Vulkan 适配器无法向 Android Surface 呈现: {error}"
            ))
        })?;
        let capabilities = surface.get_capabilities(&adapter);
        let mut config = surface
            .get_default_config(&adapter, 1, 1)
            .ok_or_else(|| Unsupported("设备没有可用的 Vulkan Surface 配置".into()))?;
        // Prefer linear swapchain formats so textures and blend math match the GLES output.
        if let Some(format) = [
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Bgra8Unorm,
        ]
        .into_iter()
        .find(|format| capabilities.formats.contains(format))
        {
            config.format = format;
        }
        config.alpha_mode = [
            wgpu::CompositeAlphaMode::Inherit,
            wgpu::CompositeAlphaMode::PreMultiplied,
        ]
        .into_iter()
        .find(|mode| capabilities.alpha_modes.contains(mode))
        .ok_or_else(|| Unsupported("设备的 Vulkan Surface 不支持透明合成".into()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("BandoriPet Vulkan"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|error| Failed(format!("Vulkan 设备初始化失败: {error}")))?;
        let device_error = Arc::new(Mutex::new(None));
        let uncaptured_error = Arc::clone(&device_error);
        device.on_uncaptured_error(Arc::new(move |error| {
            *uncaptured_error.lock().unwrap() = Some(format!("Vulkan 渲染失败: {error}"));
        }));
        let lost_error = Arc::clone(&device_error);
        device.set_device_lost_callback(move |reason, message| {
            if reason == wgpu::DeviceLostReason::Unknown {
                *lost_error.lock().unwrap() = Some(format!("Vulkan 设备丢失: {message}"));
            }
        });
        let painter = Painter::new(device, queue, config.format);
        let session = Self {
            model: None,
            painter,
            surface: Some(surface),
            instance,
            window,
            config,
            needs_configure: true,
            device_error,
        };
        session.check_device().map_err(Failed)?;
        crate::ffi::log_info(&format!(
            "Live2D 后端: Vulkan ({})",
            adapter.get_info().name
        ));
        Ok(session)
    }

    pub fn clear_model(&mut self) {
        self.model = None;
    }

    pub fn load_model(
        &mut self,
        textures: Vec<DecodedTexture>,
        meshes: &[Moc3DrawableMesh],
    ) -> Result<(), String> {
        self.model = Some(self.painter.load_model(textures, meshes)?);
        Ok(())
    }

    pub fn set_background(
        &mut self,
        pixels: &[u32],
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        self.painter.set_background(pixels, width, height)
    }

    pub fn draw(
        &mut self,
        size: [u32; 2],
        vsync: bool,
        model: Option<(&[Moc3DrawableMesh], [f32; 4])>,
        fps: Option<i32>,
    ) -> Result<bool, String> {
        self.check_device()?;
        let mode = if vsync {
            wgpu::PresentMode::Fifo
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        if self.needs_configure
            || size != [self.config.width, self.config.height]
            || mode != self.config.present_mode
        {
            self.config.width = size[0];
            self.config.height = size[1];
            self.config.present_mode = mode;
            self.surface
                .as_ref()
                .unwrap()
                .configure(&self.painter.device, &self.config);
            self.check_device()?;
            self.needs_configure = false;
        }

        use wgpu::CurrentSurfaceTexture::*;
        let frame = match self.surface.as_ref().unwrap().get_current_texture() {
            Success(frame) => frame,
            Suboptimal(frame) => {
                self.needs_configure = true;
                frame
            }
            Outdated => {
                self.needs_configure = true;
                return Ok(false);
            }
            Timeout | Occluded => return Ok(false),
            Lost => {
                self.check_device()?;
                drop(self.surface.take());
                self.surface = Some(create_surface(&self.instance, &self.window)?);
                self.needs_configure = true;
                return Ok(false);
            }
            Validation => {
                self.check_device()?;
                return Err("Vulkan 获取 Surface 帧时验证失败".into());
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let model = self
            .model
            .as_mut()
            .zip(model)
            .map(|(gpu, (meshes, transform))| (gpu, meshes, transform));
        self.painter.render(&view, size, model, fps)?;
        drop(view);
        self.painter.queue.present(frame);
        self.check_device()?;
        Ok(true)
    }

    fn check_device(&self) -> Result<(), String> {
        match self.device_error.lock().unwrap().take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

fn create_surface(
    instance: &wgpu::Instance,
    window: &Arc<NativeWindow>,
) -> Result<wgpu::Surface<'static>, String> {
    instance
        .create_surface(wgpu::SurfaceTarget::from_window_without_display(
            Arc::clone(window),
        ))
        .map_err(|error| format!("Vulkan Android Surface 创建失败: {error}"))
}
