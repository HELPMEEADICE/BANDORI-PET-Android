use std::any::Any;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use neocari::assets::DecodedTexture;
use neocari::moc3::Moc3DrawableMesh;

use crate::ffi;
use crate::framing;
use crate::gles::ModelRenderer;
use crate::model::{FaceTracking, PetModel};
use crate::overlays::{BackgroundRenderer, FpsRenderer};
use crate::vulkan_surface::VulkanSurface;

const GAZE_FOLLOW_EASING_PER_SECOND: f32 = 8.0;
const CAMERA_POSE_TIMEOUT: Duration = Duration::from_millis(250);

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn render_size(surface_width: i32, surface_height: i32, scale: f32) -> (i32, i32) {
    let width = surface_width.max(1);
    let height = surface_height.max(1);
    let scale = scale.clamp(0.5, 2.0);
    (
        ((width as f32 * scale).round() as i32).max(1),
        ((height as f32 * scale).round() as i32).max(1),
    )
}

struct ModelRequest {
    path: String,
    resources: HashMap<String, Vec<u8>>,
}

struct BackgroundRequest {
    pixels: Vec<u32>,
    width: i32,
    height: i32,
}

#[derive(Clone, Copy, Default)]
struct CameraPose {
    head: Option<[f32; 3]>,
    eyes: Option<[f32; 2]>,
}

struct ControlState {
    running: bool,
    paused: bool,
    surface_width: i32,
    surface_height: i32,
    width: i32,
    height: i32,
    render_scale: f32,
    fps_limit: i32,
    vsync_enabled: bool,
    fps_display_enabled: bool,
    pending_model: Option<ModelRequest>,
    pending_action: Option<String>,
    pending_background: Option<BackgroundRequest>,
    pending_touch: Option<(f32, f32)>,
    pending_look_at: bool,
    look_at: (f32, f32),
    camera_pose: Option<(CameraPose, Instant)>,
    pending_transform: bool,
    transform: (f32, f32, f32),
    mouth_open: f32,
    mouth_form: f32,
    last_error: String,
}

impl ControlState {
    fn new(
        surface_width: i32,
        surface_height: i32,
        fps_limit: i32,
        vsync_enabled: bool,
        render_scale: f32,
    ) -> Self {
        let surface_width = surface_width.max(1);
        let surface_height = surface_height.max(1);
        let render_scale = render_scale.clamp(0.5, 2.0);
        let (width, height) = render_size(surface_width, surface_height, render_scale);
        Self {
            running: true,
            paused: false,
            surface_width,
            surface_height,
            width,
            height,
            render_scale,
            fps_limit: if fps_limit > 0 { fps_limit } else { 60 },
            vsync_enabled,
            fps_display_enabled: false,
            pending_model: None,
            pending_action: None,
            pending_background: None,
            pending_touch: None,
            pending_look_at: false,
            look_at: (0.5, 0.5),
            camera_pose: None,
            pending_transform: false,
            transform: (0.0, 0.0, 1.0),
            mouth_open: 0.0,
            mouth_form: 0.0,
            last_error: String::new(),
        }
    }

    fn take_frame_commands(&mut self) -> FrameCommands {
        let commands = FrameCommands {
            width: self.width,
            height: self.height,
            vsync_enabled: self.vsync_enabled,
            fps_display_enabled: self.fps_display_enabled,
            model: self.pending_model.take(),
            action: self.pending_action.take(),
            background: self.pending_background.take(),
            touch: self.pending_touch.take(),
            should_look_at: self.pending_look_at,
            look_at: self.look_at,
            camera_pose: self
                .camera_pose
                .filter(|(_, received)| received.elapsed() < CAMERA_POSE_TIMEOUT)
                .map(|(pose, _)| pose)
                .unwrap_or_default(),
            transform: self.pending_transform.then_some(self.transform),
            mouth_open: self.mouth_open,
            mouth_form: self.mouth_form,
        };
        self.pending_look_at = false;
        self.pending_transform = false;
        commands
    }
}

struct FrameCommands {
    width: i32,
    height: i32,
    vsync_enabled: bool,
    fps_display_enabled: bool,
    model: Option<ModelRequest>,
    action: Option<String>,
    background: Option<BackgroundRequest>,
    touch: Option<(f32, f32)>,
    should_look_at: bool,
    look_at: (f32, f32),
    camera_pose: CameraPose,
    transform: Option<(f32, f32, f32)>,
    mouth_open: f32,
    mouth_form: f32,
}

struct SharedState {
    control: Mutex<ControlState>,
    wake: Condvar,
}

impl SharedState {
    fn set_error(&self, error: impl Into<String>) {
        let error = error.into();
        lock_unpoisoned(&self.control).last_error = error.clone();
        ffi::log_error(&error);
    }

    fn mark_stopped(&self) {
        lock_unpoisoned(&self.control).running = false;
        self.wake.notify_all();
    }

    fn next_frame(&self) -> Option<(FrameCommands, bool)> {
        let mut state = lock_unpoisoned(&self.control);
        let mut resumed = false;
        while state.running && state.paused {
            resumed = true;
            state = self
                .wake
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        if state.running {
            Some((state.take_frame_commands(), resumed))
        } else {
            None
        }
    }

    fn wait_for_frame(&self, frame_started: Instant) {
        let state = lock_unpoisoned(&self.control);
        let fps_limit = state.fps_limit;
        if !state.running || state.paused || fps_limit <= 0 {
            return;
        }

        let target = Duration::from_nanos(1_000_000_000_u64 / fps_limit as u64);
        let remaining = target.saturating_sub(frame_started.elapsed());
        if remaining.is_zero() {
            return;
        }
        drop(
            self.wake
                .wait_timeout_while(state, remaining, |state| state.running && !state.paused)
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
    }
}

pub struct RendererHandle {
    shared: Arc<SharedState>,
    render_thread: Mutex<Option<JoinHandle<()>>>,
}

impl RendererHandle {
    pub fn spawn(
        window: ffi::NativeWindow,
        width: i32,
        height: i32,
        fps_limit: i32,
        vsync_enabled: bool,
        render_scale: f32,
    ) -> Result<Self, String> {
        let control = ControlState::new(width, height, fps_limit, vsync_enabled, render_scale);
        let window = Arc::new(window);
        let shared = Arc::new(SharedState {
            control: Mutex::new(control),
            wake: Condvar::new(),
        });
        let thread_shared = Arc::clone(&shared);
        let render_thread = thread::Builder::new()
            .name("BandoriPet-Live2D".to_owned())
            .spawn(move || {
                let result =
                    catch_unwind(AssertUnwindSafe(|| render_loop(&thread_shared, &window)));
                if let Err(panic) = result {
                    thread_shared
                        .set_error(format!("Live2D 渲染线程异常: {}", panic_message(panic)));
                }
                thread_shared.mark_stopped();
            })
            .map_err(|error| format!("无法启动 Live2D 渲染线程: {error}"))?;

        Ok(Self {
            shared,
            render_thread: Mutex::new(Some(render_thread)),
        })
    }

    pub fn resize(&self, width: i32, height: i32) {
        let mut state = lock_unpoisoned(&self.shared.control);
        state.surface_width = width.max(1);
        state.surface_height = height.max(1);
        (state.width, state.height) = render_size(
            state.surface_width,
            state.surface_height,
            state.render_scale,
        );
    }

    pub fn load_model(&self, path: String, resources: HashMap<String, Vec<u8>>) {
        let mut state = lock_unpoisoned(&self.shared.control);
        state.pending_model = Some(ModelRequest { path, resources });
        state.last_error.clear();
    }

    pub fn set_render_options(&self, fps_limit: i32, vsync_enabled: bool) {
        let mut state = lock_unpoisoned(&self.shared.control);
        state.fps_limit = if fps_limit > 0 { fps_limit } else { 60 };
        state.vsync_enabled = vsync_enabled;
    }

    pub fn set_paused(&self, paused: bool) {
        lock_unpoisoned(&self.shared.control).paused = paused;
        self.shared.wake.notify_all();
    }

    pub fn set_render_scale(&self, scale: f32) {
        let mut state = lock_unpoisoned(&self.shared.control);
        state.render_scale = scale.clamp(0.5, 2.0);
        (state.width, state.height) = render_size(
            state.surface_width,
            state.surface_height,
            state.render_scale,
        );
    }

    pub fn set_fps_display_enabled(&self, enabled: bool) {
        lock_unpoisoned(&self.shared.control).fps_display_enabled = enabled;
    }

    pub fn set_transform(&self, offset_x: f32, offset_y: f32, scale: f32) {
        let mut state = lock_unpoisoned(&self.shared.control);
        state.transform = (offset_x, offset_y, scale);
        state.pending_transform = true;
    }

    pub fn set_background(&self, pixels: Vec<u32>, width: i32, height: i32) {
        lock_unpoisoned(&self.shared.control).pending_background = Some(BackgroundRequest {
            pixels,
            width,
            height,
        });
    }

    pub fn touch(&self, x_ratio: f32, y_ratio: f32) {
        lock_unpoisoned(&self.shared.control).pending_touch =
            Some((x_ratio.clamp(0.0, 1.0), y_ratio.clamp(0.0, 1.0)));
    }

    pub fn look_at(&self, x_ratio: f32, y_ratio: f32) {
        let mut state = lock_unpoisoned(&self.shared.control);
        state.look_at = (x_ratio.clamp(0.0, 1.0), y_ratio.clamp(0.0, 1.0));
        state.pending_look_at = true;
    }

    pub fn set_camera_pose(&self, head: Option<[f32; 3]>, eyes: Option<[f32; 2]>) {
        let head = head
            .filter(|values| values.iter().all(|value| value.is_finite()))
            .map(|values| values.map(|value| value.clamp(-30.0, 30.0)));
        let eyes = eyes
            .filter(|values| values.iter().all(|value| value.is_finite()))
            .map(|values| values.map(|value| value.clamp(-1.0, 1.0)));
        lock_unpoisoned(&self.shared.control).camera_pose =
            (head.is_some() || eyes.is_some()).then(|| (CameraPose { head, eyes }, Instant::now()));
    }

    pub fn play_action(&self, tag: String) {
        lock_unpoisoned(&self.shared.control).pending_action = Some(tag);
    }

    pub fn set_lip_sync(&self, open: f32, form: f32) {
        let mut state = lock_unpoisoned(&self.shared.control);
        state.mouth_open = open.clamp(0.0, 1.0);
        state.mouth_form = form.clamp(-1.0, 1.0);
    }

    pub fn last_error(&self) -> String {
        lock_unpoisoned(&self.shared.control).last_error.clone()
    }

    pub fn set_error(&self, error: impl Into<String>) {
        self.shared.set_error(error);
    }

    pub fn shutdown(&self) {
        {
            let mut state = lock_unpoisoned(&self.shared.control);
            state.running = false;
        }
        self.shared.wake.notify_all();
        if let Some(thread) = lock_unpoisoned(&self.render_thread).take()
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

impl Drop for RendererHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn panic_message(panic: Box<dyn Any + Send>) -> String {
    if let Some(message) = panic.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = panic.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic".to_owned()
    }
}

struct EglSession {
    display: ffi::EGLDisplay,
    surface: ffi::EGLSurface,
    context: ffi::EGLContext,
}

impl EglSession {
    fn create(window: &ffi::NativeWindow, vsync_enabled: bool) -> Result<Self, String> {
        let mut session = Self {
            display: ptr::null_mut(),
            surface: ptr::null_mut(),
            context: ptr::null_mut(),
        };
        session.display = unsafe { ffi::eglGetDisplay(ptr::null_mut()) };
        if session.display.is_null()
            || unsafe {
                ffi::eglInitialize(session.display, ptr::null_mut(), ptr::null_mut())
                    != ffi::EGL_TRUE
            }
        {
            return Err("EGL 初始化失败".to_owned());
        }
        if unsafe { ffi::eglBindAPI(ffi::EGL_OPENGL_ES_API) } != ffi::EGL_TRUE {
            return Err("当前 EGL 不支持 OpenGL ES API".to_owned());
        }

        let attributes = [
            ffi::EGL_RENDERABLE_TYPE,
            ffi::EGL_OPENGL_ES2_BIT,
            ffi::EGL_SURFACE_TYPE,
            ffi::EGL_WINDOW_BIT,
            ffi::EGL_RED_SIZE,
            8,
            ffi::EGL_GREEN_SIZE,
            8,
            ffi::EGL_BLUE_SIZE,
            8,
            ffi::EGL_ALPHA_SIZE,
            8,
            ffi::EGL_STENCIL_SIZE,
            8,
            ffi::EGL_NONE,
        ];
        let mut config = ptr::null_mut();
        let mut config_count = 0;
        if unsafe {
            ffi::eglChooseConfig(
                session.display,
                attributes.as_ptr(),
                &mut config,
                1,
                &mut config_count,
            )
        } != ffi::EGL_TRUE
            || config_count == 0
        {
            return Err("找不到支持 OpenGL ES 2.0 的 EGLConfig".to_owned());
        }

        session.surface = unsafe {
            ffi::eglCreateWindowSurface(session.display, config, window.as_ptr(), ptr::null())
        };
        if session.surface.is_null() {
            return Err("EGL 窗口 Surface 创建失败".to_owned());
        }

        let context_attributes = [ffi::EGL_CONTEXT_CLIENT_VERSION, 2, ffi::EGL_NONE];
        session.context = unsafe {
            ffi::eglCreateContext(
                session.display,
                config,
                ptr::null_mut(),
                context_attributes.as_ptr(),
            )
        };
        if session.context.is_null()
            || unsafe {
                ffi::eglMakeCurrent(
                    session.display,
                    session.surface,
                    session.surface,
                    session.context,
                ) != ffi::EGL_TRUE
            }
        {
            return Err("OpenGL ES 上下文创建失败".to_owned());
        }
        session.set_vsync(vsync_enabled);
        Ok(session)
    }

    fn set_vsync(&self, enabled: bool) {
        unsafe {
            ffi::eglSwapInterval(self.display, if enabled { 1 } else { 0 });
        }
    }

    fn swap_buffers(&self) -> bool {
        unsafe { ffi::eglSwapBuffers(self.display, self.surface) == ffi::EGL_TRUE }
    }
}

impl Drop for EglSession {
    fn drop(&mut self) {
        if !self.display.is_null() {
            unsafe {
                ffi::eglMakeCurrent(
                    self.display,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                );
                if !self.context.is_null() {
                    ffi::eglDestroyContext(self.display, self.context);
                }
                if !self.surface.is_null() {
                    ffi::eglDestroySurface(self.display, self.surface);
                }
                ffi::eglTerminate(self.display);
            }
        }
    }
}

fn report_result(shared: &SharedState, result: Result<(), String>) {
    if let Err(error) = result {
        shared.set_error(error);
    }
}

enum Backend {
    Vulkan(Box<VulkanSurface>),
    Gles(Box<GlesSurface>),
}

struct GlesSurface {
    // GL resources must drop before EGL releases the current context.
    model: Option<ModelRenderer>,
    background: BackgroundRenderer,
    fps: FpsRenderer,
    egl: EglSession,
    window: Arc<ffi::NativeWindow>,
    size: [i32; 2],
    vsync: bool,
}

impl Backend {
    fn create(
        window: &Arc<ffi::NativeWindow>,
        size: [i32; 2],
        vsync: bool,
    ) -> Result<Self, String> {
        match VulkanSurface::create(Arc::clone(window), size.map(|value| value as u32), vsync) {
            Ok(vulkan) => Ok(Self::Vulkan(Box::new(vulkan))),
            Err(reason) => {
                let [width, height] = size;
                window.set_buffers_geometry(width, height);
                let egl = EglSession::create(window, vsync).map_err(|error| {
                    format!("Vulkan 初始化失败: {reason}，OpenGL ES 回退失败: {error}")
                })?;
                ffi::log_info(&format!("Live2D 后端: OpenGL ES 2.0 ({reason})"));
                Ok(Self::Gles(Box::new(GlesSurface {
                    model: None,
                    background: BackgroundRenderer::default(),
                    fps: FpsRenderer::default(),
                    egl,
                    window: Arc::clone(window),
                    size,
                    vsync,
                })))
            }
        }
    }

    fn clear_model(&mut self) {
        match self {
            Self::Vulkan(vulkan) => vulkan.clear_model(),
            Self::Gles(gles) => gles.model = None,
        }
    }

    fn load_model(
        &mut self,
        textures: impl ExactSizeIterator<Item = Result<DecodedTexture, String>>,
        meshes: &[Moc3DrawableMesh],
    ) -> Result<(), String> {
        match self {
            Self::Vulkan(vulkan) => vulkan.load_model(textures, meshes),
            Self::Gles(gles) => {
                gles.model = Some(ModelRenderer::new(textures, meshes)?);
                Ok(())
            }
        }
    }

    fn set_background(&mut self, request: BackgroundRequest) -> Result<(), String> {
        match self {
            Self::Vulkan(vulkan) => {
                vulkan.set_background(&request.pixels, request.width, request.height)
            }
            Self::Gles(gles) => {
                gles.background
                    .upload(&request.pixels, request.width, request.height);
                Ok(())
            }
        }
    }

    fn draw(
        &mut self,
        shared: &SharedState,
        size: [i32; 2],
        vsync: bool,
        model: Option<(&[Moc3DrawableMesh], [f32; 4])>,
        fps: Option<i32>,
    ) -> Result<bool, String> {
        let [width, height] = size;
        match self {
            Self::Vulkan(vulkan) => vulkan.draw(size.map(|value| value as u32), vsync, model, fps),
            Self::Gles(gles) => {
                if gles.size != size {
                    gles.window.set_buffers_geometry(width, height);
                    gles.size = size;
                }
                if gles.vsync != vsync {
                    gles.egl.set_vsync(vsync);
                    gles.vsync = vsync;
                }
                unsafe {
                    ffi::glBindFramebuffer(ffi::GL_FRAMEBUFFER, 0);
                    ffi::glViewport(0, 0, width, height);
                    ffi::glClearColor(0.0, 0.0, 0.0, 0.0);
                    ffi::glClear(ffi::GL_COLOR_BUFFER_BIT);
                }
                report_result(shared, gles.background.draw(width, height));
                if let Some((gpu, (meshes, transform))) = gles.model.as_mut().zip(model) {
                    report_result(shared, gpu.draw(meshes, transform, width, height));
                }
                if let Some(fps) = fps {
                    report_result(shared, gles.fps.draw(true, fps, width, height));
                }
                if !gles.egl.swap_buffers() {
                    return Err("EGL Surface 提交帧失败".into());
                }
                Ok(true)
            }
        }
    }
}

fn render_loop(shared: &SharedState, window: &Arc<ffi::NativeWindow>) {
    let (size, vsync) = {
        let state = lock_unpoisoned(&shared.control);
        ([state.width, state.height], state.vsync_enabled)
    };
    let mut backend = match Backend::create(window, size, vsync) {
        Ok(backend) => backend,
        Err(error) => {
            shared.set_error(error);
            return;
        }
    };
    let mut model = None;
    let mut transform = (0.0, 0.0, 1.0);
    let mut previous_frame_start = Instant::now();
    let mut fps_sample_start = previous_frame_start;
    let mut frames_since_sample = 0_i32;
    let mut measured_fps = 0_i32;
    let mut look_at_active = false;
    let mut smoothed_look_at = (0.5_f32, 0.5_f32);
    let mut tracking = FaceTracking::default();
    let mut reported_tracking = false;

    while let Some((commands, resumed)) = shared.next_frame() {
        let frame_started = Instant::now();
        if resumed {
            previous_frame_start = frame_started;
            fps_sample_start = frame_started;
            frames_since_sample = 0;
            measured_fps = 0;
            tracking = FaceTracking::default();
        }
        // Process commands taken on resume too; skipping them loses model loads.
        let delta_seconds = frame_started
            .duration_since(previous_frame_start)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        previous_frame_start = frame_started;
        if let Some(request) = commands.background {
            report_result(shared, backend.set_background(request));
        }
        if let Some(value) = commands.transform {
            transform = value;
        }
        if let Some(request) = commands.model.filter(|request| !request.path.is_empty()) {
            // Release the previous CPU/GPU model before decoding its replacement.
            model = None;
            backend.clear_model();
            let result = PetModel::load(&request.path, request.resources).and_then(|mut pet| {
                let (textures, meshes) = pet.prepare_upload();
                backend.load_model(textures, meshes)?;
                Ok(pet)
            });
            match result {
                Ok(loaded) => {
                    model = Some(loaded);
                    look_at_active = false;
                    smoothed_look_at = (0.5, 0.5);
                    reported_tracking = false;
                }
                Err(error) => shared.set_error(format!("Neocari 加载模型失败: {error}")),
            }
        }
        if commands.should_look_at {
            look_at_active = true;
        }
        let easing = (delta_seconds * GAZE_FOLLOW_EASING_PER_SECOND).clamp(0.0, 1.0);
        if look_at_active {
            smoothed_look_at.0 += (commands.look_at.0 - smoothed_look_at.0) * easing;
            smoothed_look_at.1 += (commands.look_at.1 - smoothed_look_at.1) * easing;
            if (commands.look_at.0 - smoothed_look_at.0).abs() < 0.001
                && (commands.look_at.1 - smoothed_look_at.1).abs() < 0.001
            {
                smoothed_look_at = commands.look_at;
                look_at_active = false;
            }
        }
        tracking.head.advance(commands.camera_pose.head, easing);
        tracking.eyes.advance(commands.camera_pose.eyes, easing);
        let model_frame = model.as_mut().map(|pet| {
            if !reported_tracking && (tracking.head.weight > 0.0 || tracking.eyes.weight > 0.0) {
                let (head, eyes) = pet.tracking_parameter_counts();
                ffi::log_info(&format!(
                    "Camera pose reached model: {head}/3 head axes, {eyes}/2 eye axes"
                ));
                reported_tracking = true;
            }
            let matrix = framing::transform(
                pet.bounds(),
                pet.flips_y(),
                commands.width,
                commands.height,
                transform,
            );
            if let Some((x, y)) = commands.touch {
                report_result(shared, pet.touch(x, y, framing::model_point(matrix, x, y)));
            }
            if let Some(action) = commands.action {
                report_result(shared, pet.action(&action));
            }
            pet.look_at(smoothed_look_at.0, smoothed_look_at.1);
            report_result(
                shared,
                pet.update(
                    delta_seconds,
                    (commands.mouth_open, commands.mouth_form),
                    tracking,
                ),
            );
            (pet.meshes(), matrix)
        });
        match backend.draw(
            shared,
            [commands.width, commands.height],
            commands.vsync_enabled,
            model_frame,
            commands.fps_display_enabled.then_some(measured_fps),
        ) {
            Ok(true) => frames_since_sample += 1,
            Ok(false) => {}
            Err(error) => {
                shared.set_error(error);
                break;
            }
        }
        let elapsed = fps_sample_start.elapsed().as_secs_f32();
        if elapsed >= 0.5 {
            measured_fps = ((frames_since_sample as f32 / elapsed).round() as i32).clamp(0, 999);
            frames_since_sample = 0;
            fps_sample_start = Instant::now();
        }
        shared.wait_for_frame(frame_started);
    }
}
