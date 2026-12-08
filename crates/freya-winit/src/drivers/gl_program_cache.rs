use std::{
    ffi::c_void,
    fs,
    hash::{
        DefaultHasher,
        Hash,
        Hasher,
    },
    mem::{
        self,
        ManuallyDrop,
    },
    path::{
        Path,
        PathBuf,
    },
    ptr,
    sync::{
        OnceLock,
        atomic::{
            AtomicU32,
            Ordering,
        },
    },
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

static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();
static CACHE: OnceLock<ProgramCache> = OnceLock::new();
static HITS: AtomicU32 = AtomicU32::new(0);
static MISSES: AtomicU32 = AtomicU32::new(0);
static STORES: AtomicU32 = AtomicU32::new(0);

pub(crate) fn take_counts() -> [u32; 3] {
    [&HITS, &MISSES, &STORES].map(|count| count.swap(0, Ordering::Relaxed))
}

pub(crate) fn set_dir(dir: PathBuf) {
    let _ = CACHE_DIR.set(dir);
}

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
    store_with_description: unsafe extern "C" fn(*const ProgramCache, *const c_void, *const c_void),
}

static VTABLE: VTable = VTable {
    destructor,
    load,
    store,
    store_with_description: store,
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
    let bytes = unsafe { &*this }.load(key.as_bytes());
    if bytes.is_some() { &HITS } else { &MISSES }.fetch_add(1, Ordering::Relaxed);
    let data = bytes.map_or(ptr::null_mut(), |bytes| unsafe {
        mem::transmute::<Data, *mut c_void>(Data::new_copy(&bytes))
    });
    unsafe { result.write(data) };
    result
}

unsafe extern "C" fn store(this: *const ProgramCache, key: *const c_void, data: *const c_void) {
    let (key, data) = unsafe { (borrow_data(key), borrow_data(data)) };
    STORES.fetch_add(1, Ordering::Relaxed);
    unsafe { &*this }.store(key.as_bytes(), data.as_bytes());
}

unsafe fn borrow_data(data: *const c_void) -> ManuallyDrop<Data> {
    unsafe { mem::transmute::<*const c_void, ManuallyDrop<Data>>(data) }
}

impl ProgramCache {
    fn path(&self, key: &[u8]) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        self.dir.join(format!("{:016x}.bin", hasher.finish()))
    }

    fn load(&self, key: &[u8]) -> Option<Vec<u8>> {
        let (stored_key, data) = read_entry(&self.path(key))?;
        (stored_key == key).then_some(data)
    }

    fn store(&self, key: &[u8], data: &[u8]) {
        let path = self.path(key);
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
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

/// Compiles the programs stored by earlier runs, one per call, so the driver's compile cost is
/// paid while the UI is idle instead of on the frame that first draws with the program.
///
/// AMD's Windows GL driver takes about as long to load a program binary as to compile it from
/// source, so a cache hit on first use still stalls that frame for tens of milliseconds.
pub(crate) struct ProgramWarmup {
    pending: Vec<PathBuf>,
    total: usize,
    compiled: usize,
    elapsed: Duration,
    slowest: Duration,
}

impl ProgramWarmup {
    pub(crate) fn new() -> Option<Self> {
        let dir = CACHE.get()?.dir.as_path();
        let pending: Vec<PathBuf> = fs::read_dir(dir)
            .ok()?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|extension| extension == "bin"))
            .collect();
        if pending.is_empty() {
            return None;
        }
        Some(Self {
            total: pending.len(),
            pending,
            compiled: 0,
            elapsed: Duration::ZERO,
            slowest: Duration::ZERO,
        })
    }

    /// Returns false once every stored program has been tried.
    pub(crate) fn compile_next(&mut self, gr_context: &mut DirectContext) -> bool {
        let Some(path) = self.pending.pop() else {
            return false;
        };
        if let Some((key, data)) = read_entry(&path) {
            let started = Instant::now();
            // Entries that are not SkSL (written by older builds) are rejected here and get
            // rewritten as SkSL the next time Skia builds that program.
            let ok = gr_context.precompile_shader(&Data::new_copy(&key), &Data::new_copy(&data));
            if ok {
                self.compiled += 1;
            }
            let took = started.elapsed();
            tracing::info!(
                ok,
                ms = format!("{:.1}", took.as_secs_f64() * 1000.0),
                left = self.pending.len(),
                "OpenGL program warmed up"
            );
            self.elapsed += took;
            self.slowest = self.slowest.max(took);
        }
        if self.pending.is_empty() {
            tracing::info!(
                total = self.total,
                compiled = self.compiled,
                elapsed_ms = format!("{:.1}", self.elapsed.as_secs_f64() * 1000.0),
                slowest_ms = format!("{:.1}", self.slowest.as_secs_f64() * 1000.0),
                "OpenGL program warm-up finished"
            );
        }
        !self.pending.is_empty()
    }
}

pub(crate) fn apply(options: &mut ContextOptions) -> Option<&'static PathBuf> {
    let dir = CACHE_DIR.get()?;
    let cache = CACHE.get_or_init(|| ProgramCache {
        vtable: &VTABLE,
        dir: dir.clone(),
    });
    // SkSL entries are the only ones Skia can precompile, see ProgramWarmup.
    options.shader_cache_strategy = skia_bindings::GrContextOptions_ShaderCacheStrategy::SkSL;
    let options =
        unsafe { &mut *(options as *mut ContextOptions).cast::<skia_bindings::GrContextOptions>() };
    options.fPersistentCache = (cache as *const ProgramCache)
        .cast_mut()
        .cast::<skia_bindings::GrContextOptions_PersistentCache>();
    Some(dir)
}
