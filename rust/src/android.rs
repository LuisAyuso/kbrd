//! JNI glue for `dev.kbrd.KbrdService`: everything runs on the service's
//! main thread, so the state lives in a thread local.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use dfui::wgpu;
use dfui::{Embedded, Event};
use jni::JNIEnv;
use jni::objects::{JObject, JValue};
use jni::sys::{jfloat, jint, jlong};
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle,
};

use crate::keyboard::{self, Keyboard, Out};


/// Kept for the whole service, so reopening the keyboard skips GPU setup.
struct Gpu {
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    alpha: wgpu::CompositeAlphaMode,
    ui: Embedded<Keyboard>,
}

/// Fields drop in order: the surface before the window it draws to.
struct Window {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    _native: NativeWindow,
}

/// Our reference to an ANativeWindow.
struct NativeWindow(*mut ndk_sys::ANativeWindow);

impl Drop for NativeWindow {
    fn drop(&mut self) {
        // SAFETY: we own one reference, from ANativeWindow_fromSurface.
        unsafe { ndk_sys::ANativeWindow_release(self.0) }
    }
}

#[derive(Default)]
struct State {
    gpu: Option<Gpu>,
    window: Option<Window>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn surface(
    instance: &wgpu::Instance,
    native: *mut ndk_sys::ANativeWindow,
) -> Result<wgpu::Surface<'static>, wgpu::CreateSurfaceError> {
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(RawDisplayHandle::Android(AndroidDisplayHandle::new())),
        raw_window_handle: RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(
            NonNull::new(native.cast()).expect("null ANativeWindow"),
        )),
    };
    // SAFETY: `Window` holds a reference to the ANativeWindow until after the surface drops.
    unsafe { instance.create_surface_unsafe(target) }
}

fn gpu(native: *mut ndk_sys::ANativeWindow, size: (u32, u32), scale: f32) -> (Gpu, wgpu::Surface<'static>) {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc.with_env());
    let surface = surface(&instance, native).expect("can't draw to the keyboard's surface");
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    }))
    .expect("no usable GPU");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        // Outline text needs fragment-stage storage buffers.
        required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..Default::default()
    }))
    .expect("the GPU can't run dfui");
    let caps = surface.get_capabilities(&adapter);
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| !f.is_srgb())
        .unwrap_or(caps.formats[0]);
    // Transparent above the keys, where previews pop up; dfui writes straight alpha.
    let alpha = [wgpu::CompositeAlphaMode::PostMultiplied, wgpu::CompositeAlphaMode::PreMultiplied]
        .into_iter()
        .find(|m| caps.alpha_modes.contains(m))
        .unwrap_or(caps.alpha_modes[0]);
    let ui = Embedded::new(Keyboard, device.clone(), queue.clone(), format, size, scale);
    log::info!("kbrd: {:?} {format:?} {alpha:?}", adapter.get_info().name);
    let gpu = Gpu {
        instance,
        device,
        queue,
        format,
        alpha,
        ui,
    };
    (gpu, surface)
}

fn send(env: &mut JNIEnv, service: &JObject) {
    for out in keyboard::drain() {
        let r = match out {
            Out::Text(t) => match env.new_string(t) {
                Ok(s) => env
                    .call_method(service, "commit", "(Ljava/lang/String;)V", &[JValue::Object(&s)])
                    .map(drop),
                Err(e) => Err(e),
            },
            Out::Backspace => env.call_method(service, "backspace", "()V", &[]).map(drop),
            Out::Enter => env.call_method(service, "enter", "()V", &[]).map(drop),
        };
        if let Err(e) = r {
            log::error!("kbrd: {e}");
        }
    }
}

/// Draws a frame if it changed; returns when the next one is due.
fn draw(s: &mut State) -> Option<Duration> {
    let (Some(gpu), Some(w)) = (&mut s.gpu, &mut s.window) else {
        return None;
    };
    if gpu.ui.update() {
        let frame = match w.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                w.surface.configure(&gpu.device, &w.config);
                return Some(Duration::ZERO);
            }
            _ => return Some(Duration::ZERO),
        };
        let view = frame.texture.create_view(&Default::default());
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        gpu.ui.render(&mut enc, &view);
        gpu.queue.submit([enc.finish()]);
        gpu.queue.present(frame);
    }
    let next = gpu.ui.next_frame()?;
    Some(next.saturating_duration_since(Instant::now()))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_kbrd_KbrdService_nativeSurface(
    env: JNIEnv,
    _service: JObject,
    jsurface: JObject,
    width: jint,
    height: jint,
    density: jfloat,
) {
    let size = (width.max(1) as u32, height.max(1) as u32);
    // SAFETY: a live Surface from SurfaceHolder.Callback; we get our own reference.
    let native = unsafe {
        ndk_sys::ANativeWindow_fromSurface(env.get_raw().cast(), jsurface.as_raw().cast())
    };
    if native.is_null() {
        log::error!("kbrd: no ANativeWindow for the surface");
        return;
    }
    STATE.with_borrow_mut(|s| {
        s.window = None;
        let surface = match &s.gpu {
            Some(g) => surface(&g.instance, native).expect("can't draw to the keyboard's surface"),
            None => {
                let started = Instant::now();
                let (g, surface) = gpu(native, size, density);
                log::info!("kbrd: GPU ready in {:?}", started.elapsed());
                s.gpu = Some(g);
                surface
            }
        };
        let gpu = s.gpu.as_mut().unwrap();
        gpu.ui.resize(size, density);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: gpu.format,
            width: size.0,
            height: size.1,
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: gpu.alpha,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&gpu.device, &config);
        s.window = Some(Window {
            surface,
            config,
            _native: NativeWindow(native),
        });
        draw(s);
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_kbrd_KbrdService_nativeSurfaceGone(_env: JNIEnv, _service: JObject) {
    STATE.with_borrow_mut(|s| {
        s.window = None;
    });
}

/// `action` is 0 down, 1 move, 2 up, 3 cancel; x and y are physical px.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_kbrd_KbrdService_nativeTouch(
    mut env: JNIEnv,
    service: JObject,
    action: jint,
    x: jfloat,
    y: jfloat,
    density: jfloat,
) {
    let (x, y) = (x / density, y / density);
    let ev = match action {
        0 => Event::PointerDown { x, y },
        1 => Event::PointerMove { x, y },
        2 => Event::PointerUp { x, y },
        _ => Event::Cancel,
    };
    STATE.with_borrow_mut(|s| {
        if let Some(g) = &mut s.gpu {
            g.ui.event(ev);
            if action == 2 {
                g.ui.event(Event::Leave);
            }
        }
    });
    send(&mut env, &service);
}

/// Draws a frame if it changed; returns the ms until the next is due, 0 for
/// the next vsync, or -1 for none until the next touch.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_kbrd_KbrdService_nativeFrame(
    mut env: JNIEnv,
    service: JObject,
) -> jlong {
    let next = STATE.with_borrow_mut(draw).map_or(-1, |d| d.as_millis() as jlong);
    // Timers type too, e.g. a held backspace.
    send(&mut env, &service);
    next
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_kbrd_KbrdService_nativeInit(_env: JNIEnv, _class: JObject) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("kbrd"),
    );
}

/// Never called: winit's NativeActivity glue links against it, but a keyboard is a service.
#[unsafe(no_mangle)]
fn android_main(_app: dfui::AndroidApp) {}
