use std::{
    cmp::Reverse,
    collections::HashMap,
    fs::{
        self,
        File,
    },
    io::Read,
    path::{
        Path,
        PathBuf,
    },
    process,
    sync::mpsc::Receiver,
};

pub(crate) const SUBDIR: &str = "gl-programs-v1";
const MAGIC: &[u8; 8] = b"FRYAGLP1";
const MAX_ENTRIES: usize = 256;
const ENTRY_EXTENSION: &str = "bin";
const TEMP_EXTENSION: &str = "tmp";

pub(crate) type Entries = HashMap<Vec<u8>, Vec<u8>>;

pub(crate) enum Write {
    Store { key: Vec<u8>, data: Vec<u8> },
    Remove { key: Vec<u8> },
}

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

pub(crate) fn device_dir_name(vendor: &str, renderer: &str, version: &str) -> String {
    format!(
        "{:016x}",
        hash([vendor, renderer, version].join("\0").as_bytes())
    )
}

fn entry_path(dir: &Path, key: &[u8]) -> PathBuf {
    dir.join(format!("{:016x}.{ENTRY_EXTENSION}", hash(key)))
}

fn encode(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut file = Vec::with_capacity(MAGIC.len() + 8 + key.len() + data.len());
    file.extend_from_slice(MAGIC);
    file.extend_from_slice(&(key.len() as u64).to_le_bytes());
    file.extend_from_slice(key);
    file.extend_from_slice(data);
    file
}

fn decode(mut file: Vec<u8>) -> Option<(Vec<u8>, Vec<u8>)> {
    let header = MAGIC.len() + 8;
    let key_len = u64::from_le_bytes(file.get(MAGIC.len()..header)?.try_into().ok()?);
    let key_end = header.checked_add(usize::try_from(key_len).ok()?)?;
    file.get(header..key_end)?;
    let data = file.split_off(key_end);
    file.drain(..header);
    Some((file, data))
}

fn has_magic(path: &Path) -> bool {
    let mut header = [0; MAGIC.len()];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok_and(|_| &header == MAGIC)
}

fn remove_own(path: &Path) {
    if has_magic(path) {
        let _ = fs::remove_file(path);
    }
}

pub(crate) fn scan(dir: &Path) -> Entries {
    let mut entries = Entries::new();
    let Ok(read_dir) = fs::read_dir(dir) else {
        return entries;
    };
    let mut paths = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        match path.extension().and_then(|extension| extension.to_str()) {
            Some(TEMP_EXTENSION) => remove_own(&path),
            Some(ENTRY_EXTENSION) => {
                if let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) {
                    paths.push((modified, path));
                }
            }
            _ => {}
        }
    }
    paths.sort_by_key(|(modified, _)| Reverse(*modified));

    for (_, path) in paths {
        let Ok(file) = fs::read(&path) else {
            continue;
        };
        if !file.starts_with(MAGIC) {
            continue;
        }
        match decode(file) {
            Some((key, data)) if entries.len() < MAX_ENTRIES && !entries.contains_key(&key) => {
                entries.insert(key, data);
            }
            _ => {
                let _ = fs::remove_file(&path);
            }
        }
    }
    entries
}

pub(crate) fn write_loop(dir: &Path, entries: &Entries, writes: Receiver<Write>) {
    let mut known: HashMap<Vec<u8>, u64> = entries
        .iter()
        .map(|(key, data)| (key.clone(), hash(data)))
        .collect();
    for write in writes {
        match write {
            Write::Store { key, data } => {
                let data_hash = hash(&data);
                if known.get(&key) == Some(&data_hash) {
                    continue;
                }
                let path = entry_path(dir, &key);
                let temp = path.with_extension(format!("{}.{TEMP_EXTENSION}", process::id()));
                let result = fs::create_dir_all(dir)
                    .and_then(|_| fs::write(&temp, encode(&key, &data)))
                    .and_then(|_| fs::rename(&temp, &path));
                match result {
                    Ok(()) => {
                        known.insert(key, data_hash);
                    }
                    Err(error) => {
                        let _ = fs::remove_file(&temp);
                        tracing::warn!(
                            "Failed to store a GL program in {}: {error}",
                            path.display()
                        );
                    }
                }
            }
            Write::Remove { key } => {
                if known.remove(&key).is_some() {
                    remove_own(&entry_path(dir, &key));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc,
        time::{
            Duration,
            SystemTime,
        },
    };

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("freya-{name}-{}", process::id()))
            .join(SUBDIR);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_entry(dir: &Path, key: &[u8], data: &[u8], modified: SystemTime) -> PathBuf {
        let path = entry_path(dir, key);
        fs::write(&path, encode(key, data)).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        path
    }

    #[test]
    fn device_dir_name_differs_per_device_and_driver() {
        let base = device_dir_name("AMD", "Radeon RX 7800 XT", "4.6.0 24.10.1");
        assert_eq!(
            base,
            device_dir_name("AMD", "Radeon RX 7800 XT", "4.6.0 24.10.1")
        );
        assert_ne!(
            base,
            device_dir_name("AMD", "Radeon RX 6600", "4.6.0 24.10.1")
        );
        assert_ne!(
            base,
            device_dir_name("AMD", "Radeon RX 7800 XT", "4.6.0 24.12.1")
        );
        assert_ne!(
            device_dir_name("ab", "c", ""),
            device_dir_name("a", "bc", "")
        );
    }

    #[test]
    fn scan_only_deletes_files_with_the_header() {
        let dir = temp_dir("gl-programs-scan");
        let now = SystemTime::now();
        let kept = write_entry(&dir, b"key", b"data", now);
        let foreign_bin = dir.join("0123456789abcdef.bin");
        fs::write(&foreign_bin, b"old cache entry without header").unwrap();
        let foreign_other = dir.join("notes.txt");
        fs::write(&foreign_other, encode(b"x", b"y")).unwrap();
        let foreign_temp = dir.join("foreign.tmp");
        fs::write(&foreign_temp, b"not ours").unwrap();
        let stale_temp = dir.join("0000000000000001.4242.tmp");
        fs::write(&stale_temp, encode(b"partial", b"")).unwrap();
        let truncated = dir.join("0000000000000002.bin");
        let mut file = MAGIC.to_vec();
        file.extend_from_slice(&u64::MAX.to_le_bytes());
        fs::write(&truncated, file).unwrap();

        let entries = scan(&dir);

        assert_eq!(entries.len(), 1);
        assert_eq!(entries.get(b"key".as_slice()).unwrap(), b"data");
        assert!(kept.exists());
        assert!(foreign_bin.exists());
        assert!(foreign_other.exists());
        assert!(foreign_temp.exists());
        assert!(!stale_temp.exists());
        assert!(!truncated.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scan_keeps_the_newest_entries() {
        let dir = temp_dir("gl-programs-cap");
        let start = SystemTime::now() - Duration::from_secs(10_000);
        let paths: Vec<PathBuf> = (0..MAX_ENTRIES + 3)
            .map(|index| {
                let key = (index as u32).to_le_bytes();
                write_entry(
                    &dir,
                    &key,
                    b"data",
                    start + Duration::from_secs(index as u64),
                )
            })
            .collect();

        let entries = scan(&dir);

        assert_eq!(entries.len(), MAX_ENTRIES);
        for (index, path) in paths.iter().enumerate() {
            assert_eq!(path.exists(), index >= 3);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn writer_skips_known_keys_and_removes_only_its_files() {
        let dir = temp_dir("gl-programs-writer");
        let known = write_entry(&dir, b"known", b"data", SystemTime::now());
        let before = fs::metadata(&known).unwrap().modified().unwrap();
        let entries = scan(&dir);
        let foreign = entry_path(&dir, b"foreign");
        fs::write(&foreign, b"no header").unwrap();

        let (sender, receiver) = mpsc::channel();
        for write in [
            Write::Store {
                key: b"known".to_vec(),
                data: b"data".to_vec(),
            },
            Write::Store {
                key: b"new".to_vec(),
                data: b"program".to_vec(),
            },
            Write::Remove {
                key: b"foreign".to_vec(),
            },
        ] {
            sender.send(write).unwrap();
        }
        drop(sender);
        write_loop(&dir, &entries, receiver);

        assert_eq!(fs::metadata(&known).unwrap().modified().unwrap(), before);
        assert!(foreign.exists());
        let entries = scan(&dir);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries.get(b"new".as_slice()).unwrap(), b"program");

        let (sender, receiver) = mpsc::channel();
        sender
            .send(Write::Remove {
                key: b"new".to_vec(),
            })
            .unwrap();
        drop(sender);
        write_loop(&dir, &entries, receiver);
        assert!(!entry_path(&dir, b"new").exists());
        assert!(known.exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
