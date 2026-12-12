use std::{
    cmp::Reverse,
    ffi::c_void,
    fs::{
        self,
        File,
    },
    mem::{
        self,
        ManuallyDrop,
    },
    path::{
        Path,
        PathBuf,
    },
    process,
    sync::{
        OnceLock,
        mpsc::{
            self,
            Receiver,
            TryRecvError,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
        SystemTime,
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

use crate::renderer::{
    NativeEvent,
    NativeGenericEvent,
};

const MAX_ENTRIES: usize = 256;
const WARMUP_BUDGET: Duration = Duration::from_millis(4);
const ENTRY_EXTENSION: &str = "bin";

static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();
static CACHE: OnceLock<ProgramCache> = OnceLock::new();
static PROXY: OnceLock<EventLoopProxy<NativeEvent>> = OnceLock::new();

pub(crate) fn set_dir(dir: PathBuf, proxy: EventLoopProxy<NativeEvent>) {
    let _ = CACHE_DIR.set(dir);
    let _ = PROXY.set(proxy);
}

/// A Rust implementation of `GrContextOptions::PersistentCache`.
///
/// skia-safe has no binding for it, so the C++ object is laid out by hand for the MSVC x64 ABI,
/// which is why this module only builds for `windows` + `x86_64`:
/// - The object starts with a vtable pointer.
/// - Slot 0 is the scalar deleting destructor `(this, flags) -> this`. Skia never deletes the
///   cache, the client owns it.
/// - Slot 1 is `sk_sp<SkData> load(const SkData&)`. `sk_sp` is not trivially copyable, so MSVC
///   returns it through a hidden pointer passed after `this` and returns that pointer.
/// - Slots 2 and 3 are the two `store` overloads. MSVC groups overloads and orders them in
///   reverse, so their order is not relied on: both slots point to the same function, and the
///   3-argument overload's extra `description` argument (in `r9`) is ignored.
/// - `SkData&` arguments arrive as `SkData*`. `Data` is a `#[repr(transparent)]` `RCHandle`
///   around that pointer, so a borrowed one is wrapped in `ManuallyDrop` and an owned one is
///   returned with its reference count handed to Skia.
#[repr(C)]
pub(crate) struct ProgramCache {
    vtable: &'static VTable,
    dir: PathBuf,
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
    let data = unsafe { &*this }
        .load(key.as_bytes())
        .map(|bytes| Data::new_copy(&bytes));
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

fn hash_key(key: &[u8]) -> u64 {
    key.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn entry_path(dir: &Path, key: &[u8]) -> PathBuf {
    dir.join(format!("{:016x}.{ENTRY_EXTENSION}", hash_key(key)))
}

impl ProgramCache {
    fn load(&self, key: &[u8]) -> Option<Vec<u8>> {
        let path = entry_path(&self.dir, key);
        let (stored_key, data) = read_entry(&path)?;
        if stored_key != key {
            return None;
        }
        let _ = File::options()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_modified(SystemTime::now()));
        Some(data)
    }

    fn store(&self, key: &[u8], data: &[u8]) {
        let path = entry_path(&self.dir, key);
        let temp = path.with_extension(format!("{}.tmp", process::id()));
        let mut file = Vec::with_capacity(8 + key.len() + data.len());
        file.extend_from_slice(&(key.len() as u64).to_le_bytes());
        file.extend_from_slice(key);
        file.extend_from_slice(data);
        let result = fs::create_dir_all(&self.dir)
            .and_then(|_| fs::write(&temp, &file))
            .and_then(|_| fs::rename(&temp, &path));
        if let Err(error) = result {
            let _ = fs::remove_file(&temp);
            tracing::warn!(
                "Failed to store a GL program in {}: {error}",
                path.display()
            );
        }
    }
}

fn read_entry(path: &Path) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut file = fs::read(path).ok()?;
    let key_len = u64::from_le_bytes(file.get(..8)?.try_into().ok()?) as usize;
    file.get(8..8 + key_len)?;
    let data = file.split_off(8 + key_len);
    file.drain(..8);
    Some((file, data))
}

struct Entry {
    path: PathBuf,
    key: Vec<u8>,
    data: Vec<u8>,
}

fn scan(dir: &Path) -> Vec<Entry> {
    let mut entries = Vec::new();
    let Ok(read_dir) = fs::read_dir(dir) else {
        return entries;
    };
    let mut paths: Vec<(SystemTime, PathBuf)> = read_dir
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if path.extension()? != ENTRY_EXTENSION {
                return None;
            }
            Some((entry.metadata().ok()?.modified().ok()?, path))
        })
        .collect();
    paths.sort_by_key(|(modified, _)| Reverse(*modified));
    let mut kept = 0;
    for (_, path) in paths {
        if kept >= MAX_ENTRIES {
            let _ = fs::remove_file(&path);
            continue;
        }
        let Some((key, data)) = read_entry(&path) else {
            let _ = fs::remove_file(&path);
            continue;
        };
        let expected = entry_path(dir, &key);
        let path = if path == expected {
            path
        } else if expected.exists() || fs::rename(&path, &expected).is_err() {
            let _ = fs::remove_file(&path);
            continue;
        } else {
            expected
        };
        kept += 1;
        entries.push(Entry { path, key, data });
    }
    entries.reverse();
    entries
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
    scanned: Receiver<Vec<Entry>>,
    pending: Vec<Entry>,
    total: usize,
    compiled: usize,
    elapsed: Duration,
    slowest: Duration,
}

impl ProgramWarmup {
    pub(crate) fn new() -> Option<Self> {
        let dir = CACHE.get()?.dir.clone();
        let proxy = PROXY.get()?.clone();
        let (sender, scanned) = mpsc::channel();
        thread::Builder::new()
            .name("gl-program-cache".into())
            .spawn(move || {
                if sender.send(scan(&dir)).is_ok() {
                    let _ = proxy.send_event(NativeEvent::Generic(NativeGenericEvent::PollFutures));
                }
            })
            .ok()?;
        Some(Self {
            scanned,
            pending: Vec::new(),
            total: 0,
            compiled: 0,
            elapsed: Duration::ZERO,
            slowest: Duration::ZERO,
        })
    }

    pub(crate) fn run(&mut self, gr_context: &mut DirectContext) -> WarmupState {
        if self.pending.is_empty() {
            match self.scanned.try_recv() {
                Ok(entries) => self.pending = entries,
                Err(TryRecvError::Empty) => return WarmupState::Idle,
                Err(TryRecvError::Disconnected) => {
                    self.finish();
                    return WarmupState::Done;
                }
            }
        }

        let started = Instant::now();
        while started.elapsed() < WARMUP_BUDGET {
            if input_or_paint_pending() {
                return WarmupState::Idle;
            }
            let Some(entry) = self.pending.pop() else {
                self.finish();
                return WarmupState::Done;
            };
            self.total += 1;
            let compile_started = Instant::now();
            let compiled = gr_context
                .precompile_shader(&Data::new_copy(&entry.key), &Data::new_copy(&entry.data));
            let took = compile_started.elapsed();
            self.elapsed += took;
            self.slowest = self.slowest.max(took);
            if compiled {
                self.compiled += 1;
            } else {
                let _ = fs::remove_file(&entry.path);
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

pub(crate) fn apply(options: &mut ContextOptions) -> Option<&'static PathBuf> {
    let dir = CACHE_DIR.get()?;
    let cache = CACHE.get_or_init(|| ProgramCache {
        vtable: &VTABLE,
        dir: dir.clone(),
    });
    options.shader_cache_strategy = skia_bindings::GrContextOptions_ShaderCacheStrategy::SkSL;
    let options =
        unsafe { &mut *(options as *mut ContextOptions).cast::<skia_bindings::GrContextOptions>() };
    options.fPersistentCache = (cache as *const ProgramCache)
        .cast_mut()
        .cast::<skia_bindings::GrContextOptions_PersistentCache>();
    Some(dir)
}
