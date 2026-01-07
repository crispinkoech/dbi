use std::collections::HashMap;
use std::io::Result;

use crate::storage::entry::Entry;
use crate::storage::log::Log;

/// A key-value store, that persists the keys and values as bytes. We store them on a
/// hashmap for fast(er) access as well as in a log file to guarantee durability.
pub struct Store {
    log: Log,
    data: HashMap<Vec<u8>, Vec<u8>>,
}

impl Store {
    /// Opens the store and sets up the necessary log file. The contents of the log file
    /// are re-applied to set up the previous (final) state of the store in-memory.
    pub fn open(log_filename: &str) -> Result<Self> {
        let mut log = Log::open(log_filename)?;
        let mut data = HashMap::new();
        while let Ok(Some(entry)) = log.read() {
            if entry.deleted {
                data.remove(&entry.key);
            } else {
                data.insert(entry.key, entry.value);
            }
        }
        Ok(Self { log, data })
    }

    pub fn close(self) {}

    pub fn get(&self, key: &[u8]) -> Result<Option<&[u8]>> {
        match self.data.get(key) {
            Some(data) => Ok(Some(data)),
            None => Ok(None),
        }
    }

    pub fn set(&mut self, key: &[u8], value: &[u8]) -> Result<bool> {
        self.set_ex(key, value, StoreSetMode::Upsert)
    }

    pub fn delete(&mut self, key: &[u8]) -> Result<bool> {
        if self.data.remove(key).is_some() {
            self.log.write(&Entry::from(key, &[], true))?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub(crate) fn set_ex(&mut self, key: &[u8], value: &[u8], mode: StoreSetMode) -> Result<bool> {
        let exists = self.data.contains_key(key);
        match mode {
            StoreSetMode::Insert if exists => Ok(false),
            StoreSetMode::Update if !exists => Ok(false),
            _ => {
                self.log.write(&Entry::from(key, value, false))?;
                self.data.insert(key.to_vec(), value.to_vec());
                Ok(true)
            }
        }
    }
}

pub(crate) enum StoreSetMode {
    Insert,
    Update,
    Upsert,
}

#[cfg(test)]
mod test {
    use super::{Store, StoreSetMode};
    use std::fs::{OpenOptions, remove_file};
    use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};

    static K1_BYTES: [u8; 2] = [107, 49];
    static V1_BYTES: [u8; 2] = [118, 49];

    #[test]
    fn test_store() {
        let filename = ".test_db";
        let mut store = Store::open(filename).unwrap();
        // Test set
        assert!(store.set(&K1_BYTES, &V1_BYTES).unwrap());
        assert!(store.set("k2".as_bytes(), "v2".as_bytes()).unwrap());
        // Test get 'k1' (that exists)
        if let Some(k1_bytes) = store.get(&K1_BYTES).unwrap() {
            let k1 = str::from_utf8(k1_bytes).unwrap();
            assert_eq!(k1, "v1", "Expected `'v1'`, but found `'{k1}'`");
        } else {
            panic!("Expected a value from Store but got `None`");
        }
        // Test get 'hmm' (that does not exist)
        if let Some(hmm_bytes) = store.get("hmm".as_bytes()).unwrap() {
            let hmm = str::from_utf8(hmm_bytes).unwrap();
            panic!("Expected `None` but got `'{hmm}'`");
        }
        // Test delete 'k1' (that exists)
        assert!(
            store.delete(&K1_BYTES).unwrap(),
            "Expected `delete('k1')` to return `true` but got `false`",
        );
        if let Some(k1_bytes) = store.get(&K1_BYTES).unwrap() {
            let k1 = str::from_utf8(k1_bytes).unwrap();
            panic!("Expected `None` after delete but got `'{k1}'`");
        }
        // Test delete 'hmm' (that does not exist)
        assert!(
            !store.delete("hmm".as_bytes()).unwrap(),
            "Expected `delete('hmm')` to return `false` but got `true`",
        );
        // Close & reopen store
        store.close();
        let store = Store::open(filename).unwrap();
        // Test get 'k2' (that still exists)
        if let Some(k2_bytes) = store.get("k2".as_bytes()).unwrap() {
            let k2 = str::from_utf8(k2_bytes).unwrap();
            assert_eq!(k2, "v2", "Expected `'v2'`, but found `'{k2}'`");
        } else {
            panic!("Expected a value from Store but got `None`");
        }
        // Test get 'hmm' (that does not exist)
        if let Some(hmm_bytes) = store.get("hmm".as_bytes()).unwrap() {
            let hmm = str::from_utf8(hmm_bytes).unwrap();
            panic!("Expected `None` but got `'{hmm}'`");
        }
        // Finally remove test db file.
        remove_file(filename).unwrap();
    }

    #[test]
    fn test_store_set_mode() {
        let filename = ".test_db_set_mode";
        let mut store = Store::open(filename).unwrap();

        assert_eq!(
            store
                .set_ex(&K1_BYTES, &V1_BYTES, StoreSetMode::Update)
                .unwrap(),
            false,
        );
        assert_eq!(
            store
                .set_ex(&K1_BYTES, &V1_BYTES, StoreSetMode::Update)
                .unwrap(),
            false,
        );
        assert_eq!(
            store
                .set_ex(&K1_BYTES, &V1_BYTES, StoreSetMode::Insert)
                .unwrap(),
            true,
        );
        assert_eq!(
            store
                .set_ex(&K1_BYTES, "xx".as_bytes(), StoreSetMode::Insert)
                .unwrap(),
            false,
        );
        assert_eq!(
            store
                .set_ex(&K1_BYTES, "yy".as_bytes(), StoreSetMode::Update)
                .unwrap(),
            true,
        );
        assert_eq!(
            store
                .set_ex(&K1_BYTES, "zz".as_bytes(), StoreSetMode::Upsert)
                .unwrap(),
            true,
        );
        assert_eq!(
            store
                .set_ex("k2".as_bytes(), "tt".as_bytes(), StoreSetMode::Upsert)
                .unwrap(),
            true,
        );

        // Finally remove test db file.
        remove_file(filename).unwrap();
    }

    #[test]
    fn test_store_truncated_log_recovery() {
        let filename = ".test_truncated_file";
        prep_log_file(filename);

        let log_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .mode(0o644)
            .open(filename)
            .unwrap();
        // Truncate log file
        log_file
            .set_len(log_file.metadata().unwrap().size() - 1)
            .unwrap();
        log_file.sync_all().unwrap();

        // Reopen log file
        let store = Store::open(filename).unwrap();
        if let Some(k1_bytes) = store.get(&K1_BYTES).unwrap() {
            let k1 = str::from_utf8(k1_bytes).unwrap();
            assert_eq!(k1, "v1", "Expected `'v1'`, but found `'{k1}'`");
        } else {
            panic!("Expected a value from Store but got `None`");
        }
        if let Some(k2_bytes) = store.get("k2".as_bytes()).unwrap() {
            let hmm = str::from_utf8(k2_bytes).unwrap();
            panic!("Expected `None` but got `'{hmm}'`");
        }
        // Finally remove test file.
        remove_file(filename).unwrap();
    }

    #[test]
    fn test_store_bad_checksum() {
        let filename = ".test_bad_checksum_file";
        prep_log_file(filename);

        let log_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .mode(0o644)
            .open(filename)
            .unwrap();
        log_file
            .write_at(&[0], log_file.metadata().unwrap().size() - 1)
            .unwrap();
        log_file.sync_all().unwrap();

        // Reopen log file
        let store = Store::open(filename).unwrap();
        if let Some(k1_bytes) = store.get(&K1_BYTES).unwrap() {
            let k1 = str::from_utf8(k1_bytes).unwrap();
            assert_eq!(k1, "v1", "Expected `'v1'`, but found `'{k1}'`");
        } else {
            panic!("Expected a value from Store but got `None`");
        }
        if let Some(k2_bytes) = store.get("k2".as_bytes()).unwrap() {
            let hmm = str::from_utf8(k2_bytes).unwrap();
            panic!("Expected `None` but got `'{hmm}'`");
        }
        // Finally remove test file.
        remove_file(filename).unwrap();
    }

    fn prep_log_file(filename: &str) {
        let _ = remove_file(filename);
        let mut store = Store::open(filename).unwrap();
        store.set(&K1_BYTES, &V1_BYTES).unwrap();
        store.set("k2".as_bytes(), "v2".as_bytes()).unwrap();
        store.close();
    }
}
