#[cfg(target_os = "windows")]
use std::time::Instant;
use std::{
    ffi::{
        CStr,
        CString,
        c_void,
    },
    mem::transmute,
    num::NonZeroU32,
    ptr::null_mut,
    sync::atomic::{
        AtomicPtr,
        Ordering,
    },
};

use freya_engine::prelude::{
    Budgeted,
    Canvas,
    Color,
    ColorType,
    DirectContext,
    Font,
    FontMgr,
    FontStyle,
    Format,
    FramebufferInfo,
    ImageInfo,
    Interface,
    Paint,
    Surface as SkiaSurface,
    SurfaceOrigin,
    backend_render_targets,
    direct_contexts,
    raster_n32_premul,
    render_target,
};
use gl::{
    types::*,
    *,
};
use glutin::{
    config::{
        Config,
        ConfigTemplateBuilder,
        GlConfig,
    },
    context::{
        ContextApi,
        ContextAttributesBuilder,
        GlProfile,
        NotCurrentGlContext,
        PossiblyCurrentContext,
    },
    display::{
        GetGlDisplay,
        GlDisplay,
    },
    prelude::{
        GlSurface,
        PossiblyCurrentGlContext,
    },
    surface::{
        Surface as GlutinSurface,
        SurfaceAttributesBuilder,
        SwapInterval,
        WindowSurface,
    },
};
use glutin_winit::{
    ApiPreference,
    DisplayBuilder,
};
use raw_window_handle::HasWindowHandle;
use winit::{
    dpi::PhysicalSize,
    event_loop::ActiveEventLoop,
    window::{
        Window,
        WindowAttributes,
    },
};

use crate::drivers::surface::wrap_render_target;

/// Graphics driver using OpenGL.
pub struct OpenGLDriver {
    pub(crate) gr_context: DirectContext,
    pub(crate) gl_surface: GlutinSurface<WindowSurface>,
    pub(crate) gl_context: PossiblyCurrentContext,
    pub(crate) fb_info: FramebufferInfo,
    pub(crate) num_samples: usize,
    pub(crate) stencil_size: usize,
    pub(crate) surface: SkiaSurface,
    pub(crate) gpu_name: Option<String>,
    #[cfg(target_os = "windows")]
    last_present: Option<Instant>,
}

impl Drop for OpenGLDriver {
    fn drop(&mut self) {
        if !self.gl_context.is_current() && self.gl_context.make_current(&self.gl_surface).is_err()
        {
            self.gr_context.abandon();
            return;
        }

        self.gr_context.release_resources_and_abandon();
    }
}

impl OpenGLDriver {
    pub fn resource_cache_usage(&self) -> (usize, usize) {
        let usage = self.gr_context.resource_cache_usage();
        (usage.resource_bytes, self.gr_context.resource_cache_limit())
    }

    pub fn new(
        event_loop: &ActiveEventLoop,
        window_attributes: WindowAttributes,
        gpu_resource_cache_limit: usize,
    ) -> Result<(Self, Window), Box<dyn std::error::Error>> {
        let transparent = window_attributes.transparent;
        let template = Self::config_template(transparent);

        let build_with_preference =
            |preference| -> Result<(Self, Window), Box<dyn std::error::Error>> {
                let display_builder = DisplayBuilder::new()
                    .with_preference(preference)
                    .with_window_attributes(Some(window_attributes.clone()));
                let (window, gl_config) =
                    display_builder.build(event_loop, template.clone(), |configs| {
                        Self::pick_config(configs, transparent)
                    })?;
                let window = window.ok_or("OpenGL display builder returned no window")?;
                let driver = Self::build(&gl_config, &window, gpu_resource_cache_limit)?;

                Ok((driver, window))
            };

        match build_with_preference(ApiPreference::FallbackEgl) {
            Ok(result) => Ok(result),
            Err(error) => {
                tracing::warn!("OpenGL initialization failed, retrying with EGL: {error}");
                build_with_preference(ApiPreference::PreferEgl)
            }
        }
    }

    /// Build the driver on an existing window instead of creating a new one.
    pub fn from_window(
        event_loop: &ActiveEventLoop,
        window: &Window,
        gpu_resource_cache_limit: usize,
        transparent: bool,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let template = Self::config_template(transparent)
            .compatible_with_native_window(window.window_handle()?.as_raw());

        let build_with_preference = |preference| -> Result<Self, Box<dyn std::error::Error>> {
            let display_builder = DisplayBuilder::new().with_preference(preference);
            let (_, gl_config) =
                display_builder.build(event_loop, template.clone(), |configs| {
                    Self::pick_config(configs, transparent)
                })?;

            Self::build(&gl_config, window, gpu_resource_cache_limit)
        };

        match build_with_preference(ApiPreference::FallbackEgl) {
            Ok(driver) => Ok(driver),
            Err(error) => {
                tracing::warn!("OpenGL recovery failed, retrying with EGL: {error}");
                build_with_preference(ApiPreference::PreferEgl)
            }
        }
    }

    fn build(
        gl_config: &Config,
        window: &Window,
        gpu_resource_cache_limit: usize,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let window_handle = window.window_handle()?.as_raw();

        let context_attributes = [
            ContextAttributesBuilder::new()
                .with_profile(GlProfile::Core)
                .build(Some(window_handle)),
            ContextAttributesBuilder::new()
                .with_profile(GlProfile::Compatibility)
                .build(Some(window_handle)),
            ContextAttributesBuilder::new()
                .with_context_api(ContextApi::Gles(None))
                .build(Some(window_handle)),
        ];

        let create_context = |attributes| {
            unsafe { gl_config.display().create_context(gl_config, attributes) }
                .inspect_err(|error| tracing::warn!("Failed to create an OpenGL context: {error}"))
                .ok()
        };
        let not_current_gl_context = context_attributes
            .iter()
            .find_map(create_context)
            .ok_or("could not create an OpenGL context with any profile")?;

        let size = window.inner_size();

        let attrs = SurfaceAttributesBuilder::<WindowSurface>::new().build(
            window_handle,
            NonZeroU32::new(size.width).ok_or("OpenGL window has zero width")?,
            NonZeroU32::new(size.height).ok_or("OpenGL window has zero height")?,
        );

        let gl_surface = unsafe {
            gl_config
                .display()
                .create_window_surface(gl_config, &attrs)?
        };

        let load_gl = || {
            load_with(|s| {
                gl_config
                    .display()
                    .get_proc_address(CString::new(s).unwrap().as_c_str())
            })
        };

        let mut gl_context = not_current_gl_context.make_current(&gl_surface)?;
        load_gl();

        let terascale = is_terascale();
        if terascale {
            let mut profile_mask = 0;
            unsafe { GetIntegerv(CONTEXT_PROFILE_MASK, &mut profile_mask) };
            if profile_mask as GLenum & CONTEXT_CORE_PROFILE_BIT != 0 {
                match create_context(&context_attributes[1]) {
                    Some(context) => {
                        gl_context = context.make_current(&gl_surface)?;
                        load_gl();
                    }
                    None => tracing::warn!("TeraScale: no compatibility context"),
                }
            }
            tracing::warn!(
                version = gl_string(VERSION).unwrap_or_default(),
                "TeraScale: reporting GLSL 1.20 to Skia"
            );
        }

        if let Err(error) =
            gl_surface.set_swap_interval(&gl_context, SwapInterval::Wait(NonZeroU32::MIN))
        {
            tracing::warn!("Failed to enable OpenGL vsync: {error}");
        }

        let interface = Interface::new_load_with(|name| {
            if name == "eglGetCurrentDisplay" {
                return std::ptr::null();
            }
            let address = gl_config
                .display()
                .get_proc_address(CString::new(name).unwrap().as_c_str());
            if terascale && name == "glGetString" && !address.is_null() {
                REAL_GET_STRING.store(address.cast_mut(), Ordering::Relaxed);
                return get_string_glsl_120 as *const c_void;
            }
            address
        })
        .ok_or("could not create OpenGL interface")?;

        let fb_info = {
            let mut fboid: GLint = 0;
            unsafe { GetIntegerv(FRAMEBUFFER_BINDING, &mut fboid) };

            FramebufferInfo {
                fboid: fboid.try_into()?,
                format: Format::RGBA8.into(),
                ..Default::default()
            }
        };

        let gpu_name = gl_string(RENDERER);
        tracing::info!(
            gpu = gpu_name.as_deref().unwrap_or_default(),
            version = gl_string(VERSION).unwrap_or_default(),
            glsl = gl_string(SHADING_LANGUAGE_VERSION).unwrap_or_default(),
            "Created OpenGL context"
        );

        let num_samples = gl_config.num_samples() as usize;
        let stencil_size = gl_config.stencil_size() as usize;

        let mut gr_context = direct_contexts::make_gl(interface, None)
            .ok_or("could not create OpenGL direct context")?;

        gr_context.set_resource_cache_limit(gpu_resource_cache_limit);

        let render_target = backend_render_targets::make_gl(
            (size.width as i32, size.height as i32),
            num_samples,
            stencil_size,
            fb_info,
        );
        let surface = wrap_render_target(
            &mut gr_context,
            &render_target,
            SurfaceOrigin::BottomLeft,
            ColorType::RGBA8888,
        )
        .ok_or("could not create OpenGL skia surface")?;

        let driver = OpenGLDriver {
            gl_context,
            gl_surface,
            gr_context,
            num_samples,
            stencil_size,
            fb_info,
            surface,
            gpu_name,
            #[cfg(target_os = "windows")]
            last_present: None,
        };

        Ok(driver)
    }

    pub(crate) fn draws_text(&mut self) -> bool {
        const SIZE: i32 = 48;

        if !self.gl_context.is_current() && self.gl_context.make_current(&self.gl_surface).is_err()
        {
            return true;
        }
        let mut major_version = 0;
        unsafe { GetIntegerv(MAJOR_VERSION, &mut major_version) };
        if major_version != 3 {
            return true;
        }

        let Some(typeface) = FontMgr::new().legacy_make_typeface(None, FontStyle::normal()) else {
            return true;
        };
        let font = Font::new(typeface, 32.0);
        let draw = |canvas: &Canvas| {
            canvas.clear(Color::WHITE);
            let mut paint = Paint::default();
            paint.set_anti_alias(true);
            paint.set_color(Color::BLACK);
            canvas.draw_str("H", (8, 40), &font, &paint);
        };

        let info = ImageInfo::new_n32_premul((SIZE, SIZE), None);
        let row_bytes = info.min_row_bytes();
        let covered_pixels = |surface: &mut SkiaSurface| {
            let mut pixels = vec![0u8; row_bytes * SIZE as usize];
            surface
                .read_pixels(&info, &mut pixels, row_bytes, (0, 0))
                .then(|| {
                    pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|pixel| pixel[1] < 128)
                        .count()
                })
        };

        let Some(mut reference) = raster_n32_premul((SIZE, SIZE)) else {
            return true;
        };
        draw(reference.canvas());

        let Some(mut surface) = render_target(
            &mut self.gr_context,
            Budgeted::No,
            &info,
            None,
            SurfaceOrigin::TopLeft,
            None,
            false,
            None,
        ) else {
            return true;
        };
        draw(surface.canvas());
        self.gr_context.flush_and_submit();

        match (covered_pixels(&mut reference), covered_pixels(&mut surface)) {
            (Some(expected), Some(drawn)) => {
                let draws_text = expected == 0 || drawn * 2 >= expected;
                tracing::info!(expected, drawn, "OpenGL text probe");
                if !draws_text {
                    tracing::warn!(
                        expected,
                        drawn,
                        version = gl_string(VERSION),
                        glsl = gl_string(SHADING_LANGUAGE_VERSION),
                        "OpenGL dropped a test glyph"
                    );
                }
                draws_text
            }
            _ => true,
        }
    }

    pub fn present(&mut self, window: &Window, render: impl FnOnce(&mut SkiaSurface)) {
        if !self.gl_context.is_current() {
            self.gl_context.make_current(&self.gl_surface).unwrap();
        }

        render(&mut self.surface);

        window.pre_present_notify();
        self.gr_context.flush_submit_and_sync_cpu();
        if let Err(error) = self.gl_surface.swap_buffers(&self.gl_context) {
            tracing::error!("Failed to swap buffers: {:?}", error);
        }

        #[cfg(target_os = "windows")]
        crate::drivers::wait_for_display(window, &mut self.last_present);
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        let render_target = backend_render_targets::make_gl(
            (size.width as i32, size.height as i32),
            self.num_samples,
            self.stencil_size,
            self.fb_info,
        );
        let surface = wrap_render_target(
            &mut self.gr_context,
            &render_target,
            SurfaceOrigin::BottomLeft,
            ColorType::RGBA8888,
        )
        .expect("Could not create skia surface");

        self.gl_surface.resize(
            &self.gl_context,
            NonZeroU32::new(size.width.max(1)).unwrap(),
            NonZeroU32::new(size.height.max(1)).unwrap(),
        );

        self.surface = surface;
    }

    fn config_template(transparent: bool) -> ConfigTemplateBuilder {
        ConfigTemplateBuilder::new()
            // Always with alpha on Android, without it, Skia cannot read the window's
            // framebuffer back there, and a backdrop blur silently draws nothing.
            .with_alpha_size(if transparent || cfg!(target_os = "android") {
                8
            } else {
                0
            })
            .with_transparency(transparent)
    }

    /// Pick the OpenGL config.
    fn pick_config(configs: Box<dyn Iterator<Item = Config> + '_>, transparent: bool) -> Config {
        configs
            .max_by_key(|config| {
                let supports_transparency =
                    transparent && config.supports_transparency().unwrap_or(false);

                (
                    config.hardware_accelerated(),
                    supports_transparency,
                    -(config.num_samples() as i32),
                )
            })
            .expect("at least one OpenGL config")
    }
}

static REAL_GET_STRING: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

extern "system" fn get_string_glsl_120(name: GLenum) -> *const GLubyte {
    if name == SHADING_LANGUAGE_VERSION {
        return c"1.20".as_ptr().cast();
    }
    let real: extern "system" fn(GLenum) -> *const GLubyte =
        unsafe { transmute(REAL_GET_STRING.load(Ordering::Relaxed)) };
    real(name)
}

fn is_terascale() -> bool {
    let (Some(vendor), Some(renderer)) = (gl_string(VENDOR), gl_string(RENDERER)) else {
        return false;
    };
    if !vendor.starts_with("ATI") {
        return false;
    }
    let Some((_, model)) = renderer.split_once("Radeon ") else {
        return false;
    };
    let model = model.strip_prefix("HD ").unwrap_or(model);
    let digits: String = model.chars().take_while(char::is_ascii_digit).collect();
    digits.len() == 4 && matches!(digits.as_bytes()[0], b'2'..=b'4')
}

fn gl_string(name: GLenum) -> Option<String> {
    let value = unsafe { GetString(name) };
    (!value.is_null()).then(|| {
        unsafe { CStr::from_ptr(value.cast()) }
            .to_string_lossy()
            .into_owned()
    })
}
