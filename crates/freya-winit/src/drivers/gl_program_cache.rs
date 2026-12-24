use std::{
    collections::hash_map::Iter,
    ffi::c_void,
    mem::{
        self,
        ManuallyDrop,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Mutex,
        Once,
        OnceLock,
        mpsc::{
            self,
            Sender,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use freya_engine::prelude::{
    Data,
    DirectContext,
    gpu::ContextOptions,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetQueueStatus,
    QS_INPUT,
    QS_PAINT,
};
use winit::event_loop::EventLoopProxy;

use crate::{
    drivers::gl_program_store::{
        self,
        Entries,
        Write,
    },
    renderer::{
        NativeEvent,
        NativeGenericEvent,
    },
};

const WARMUP_BUDGET: Duration = Duration::from_millis(4);

static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();
static DEVICE_DIR: OnceLock<PathBuf> = OnceLock::new();
static PROXY: Mutex<Option<EventLoopProxy<NativeEvent>>> = Mutex::new(None);
static START: Once = Once::new();
static CACHE: ProgramCache = ProgramCache { vtable: &VTABLE };
static ENTRIES: OnceLock<Entries> = OnceLock::new();
static WRITER: OnceLock<Sender<Write>> = OnceLock::new();

pub(crate) fn set_dir(dir: PathBuf, proxy: EventLoopProxy<NativeEvent>) {
    if CACHE_DIR.set(dir.join(gl_program_store::SUBDIR)).is_ok() {
        *PROXY.lock().unwrap_or_else(|error| error.into_inner()) = Some(proxy);
    }
}

fn start(dir: &'static Path) {
    START.call_once(|| {
        let Some(proxy) = PROXY
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        else {
            return;
        };
        let (sender, writes) = mpsc::channel();
        let _ = WRITER.set(sender);
        let _ = thread::Builder::new()
            .name("gl-program-cache".into())
            .spawn(move || {
                let entries = ENTRIES.get_or_init(|| gl_program_store::scan(dir));
                let _ = proxy.send_event(NativeEvent::Generic(NativeGenericEvent::PollFutures));
                gl_program_store::write_loop(dir, entries, writes);
            });
    });
}

pub(crate) fn wanted(vendor: &str) -> bool {
    vendor.starts_with("ATI Technologies")
        || vendor.starts_with("AMD")
        || vendor.starts_with("Advanced Micro Devices")
}

#[repr(C)]
pub(crate) struct ProgramCache {
    vtable: &'static VTable,
}

#[repr(C)]
struct VTable {
    destructor: unsafe extern "C" fn(*mut ProgramCache, u32) -> *mut ProgramCache,
    load: unsafe extern "C" fn(
        *const ProgramCache,
        *mut *mut c_void,
        *const c_void,
    ) -> *mut *mut c_void,
    store: unsafe extern "C" fn(*const ProgramCache, *const c_void, *const c_void),
    store_overload: unsafe extern "C" fn(*const ProgramCache, *const c_void, *const c_void),
}

const _: () = assert!(mem::size_of::<Data>() == mem::size_of::<*mut c_void>());
const _: () = assert!(mem::size_of::<Option<Data>>() == mem::size_of::<*mut c_void>());

static VTABLE: VTable = VTable {
    destructor,
    load,
    store,
    store_overload: store,
};

unsafe extern "C" fn destructor(this: *mut ProgramCache, _flags: u32) -> *mut ProgramCache {
    this
}

unsafe extern "C" fn load(
    this: *const ProgramCache,
    result: *mut *mut c_void,
    key: *const c_void,
) -> *mut *mut c_void {
    let key = unsafe { borrow_data(key) };
    let data = unsafe { &*this }.load(key.as_bytes()).map(Data::new_copy);
    unsafe { result.write(mem::transmute::<Option<Data>, *mut c_void>(data)) };
    result
}

unsafe extern "C" fn store(this: *const ProgramCache, key: *const c_void, data: *const c_void) {
    let (key, data) = unsafe { (borrow_data(key), borrow_data(data)) };
    unsafe { &*this }.store(key.as_bytes(), data.as_bytes());
}

unsafe fn borrow_data(data: *const c_void) -> ManuallyDrop<Data> {
    unsafe { mem::transmute::<*const c_void, ManuallyDrop<Data>>(data) }
}

impl ProgramCache {
    fn load(&self, key: &[u8]) -> Option<&'static [u8]> {
        ENTRIES.get()?.get(key).map(Vec::as_slice)
    }

    fn store(&self, key: &[u8], data: &[u8]) {
        if let Some(writer) = WRITER.get() {
            let _ = writer.send(Write::Store {
                key: key.to_vec(),
                data: data.to_vec(),
            });
        }
    }
}

fn input_or_paint_pending() -> bool {
    unsafe { GetQueueStatus(QS_INPUT | QS_PAINT) >> 16 != 0 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WarmupState {
    Compiling,
    Idle,
    Done,
}

pub(crate) struct ProgramWarmup {
    entries: Option<Iter<'static, Vec<u8>, Vec<u8>>>,
    total: usize,
    compiled: usize,
    elapsed: Duration,
    slowest: Duration,
}

impl ProgramWarmup {
    pub(crate) fn new() -> Self {
        Self {
            entries: None,
            total: 0,
            compiled: 0,
            elapsed: Duration::ZERO,
            slowest: Duration::ZERO,
        }
    }

    pub(crate) fn run(&mut self, gr_context: &mut DirectContext) -> WarmupState {
        let entries = match &mut self.entries {
            Some(entries) => entries,
            None => match ENTRIES.get() {
                Some(entries) => self.entries.insert(entries.iter()),
                None => return WarmupState::Idle,
            },
        };

        let started = Instant::now();
        while started.elapsed() < WARMUP_BUDGET {
            if input_or_paint_pending() {
                return WarmupState::Idle;
            }
            let Some((key, data)) = entries.next() else {
                self.finish();
                return WarmupState::Done;
            };
            self.total += 1;
            let compile_started = Instant::now();
            let compiled =
                gr_context.precompile_shader(&Data::new_copy(key), &Data::new_copy(data));
            let took = compile_started.elapsed();
            self.elapsed += took;
            self.slowest = self.slowest.max(took);
            if compiled {
                self.compiled += 1;
            } else if let Some(writer) = WRITER.get() {
                let _ = writer.send(Write::Remove { key: key.clone() });
            }
        }
        WarmupState::Compiling
    }

    fn finish(&self) {
        tracing::info!(
            total = self.total,
            compiled = self.compiled,
            elapsed_ms = format!("{:.1}", self.elapsed.as_secs_f64() * 1000.0),
            slowest_ms = format!("{:.1}", self.slowest.as_secs_f64() * 1000.0),
            "OpenGL program warm-up finished"
        );
    }
}

pub(crate) fn apply(
    options: &mut ContextOptions,
    vendor: &str,
    renderer: &str,
    version: &str,
) -> Option<&'static PathBuf> {
    if !wanted(vendor) {
        return None;
    }
    let device_dir = CACHE_DIR
        .get()?
        .join(gl_program_store::device_dir_name(vendor, renderer, version));
    let dir = DEVICE_DIR.get_or_init(|| device_dir.clone());
    if *dir != device_dir {
        return None;
    }
    start(dir.as_path());
    options.shader_cache_strategy = skia_bindings::GrContextOptions_ShaderCacheStrategy::SkSL;
    let options =
        unsafe { &mut *(options as *mut ContextOptions).cast::<skia_bindings::GrContextOptions>() };
    options.fPersistentCache = (&CACHE as *const ProgramCache)
        .cast_mut()
        .cast::<skia_bindings::GrContextOptions_PersistentCache>();
    Some(dir)
}
