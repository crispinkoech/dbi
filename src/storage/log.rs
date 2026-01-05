use std::fs::{File, OpenOptions};
use std::io::{Result, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::storage::entry::Entry;

/// A log for the operations written to our key-value store. Each time an item is
/// inserted, updated or deleted, the change is written to the log file. As such,
/// re-applying all the contents in the file sequentially will result in a final
/// state that holds the latest value of each key.
pub struct Log {
    pub(crate) file: File,
}

impl Log {
    pub fn open(filename: &str) -> Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .mode(0o644)
            .open(filename)?;
        // Fsync parent directory to ensure newly created file persists even after crash.
        File::open(
            if let Some(directory) = Path::new(filename).parent()
                && directory != ""
            {
                directory
            } else {
                Path::new(".")
            },
        )?
        .sync_all()?;
        Ok(Self { file })
    }

    pub fn close(self) {}

    /// Read from the log file, yielding a new entry if there is one, or `None` otherwise
    pub fn read(&mut self) -> Result<Option<Entry>> {
        Entry::decode(&mut self.file)
    }

    /// Publish a new entry at the end of the log file.
    pub fn write(&mut self, entry: &Entry) -> Result<()> {
        match self.file.write_all(entry.encode().as_slice()) {
            Ok(_) => {
                self.file.sync_data()?;
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
}
