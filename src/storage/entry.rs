use std::io::{ErrorKind, Read, Result};

use crc32fast;

/// A key-value pair, with methods to serialize/deserialize it to/from bytes. This makes
/// it possible read/write the pair to/from disk as well. The encoded result has the
/// following format:
///```text
/// | checksum | key size | val size | deleted | key data | val data |
/// | 4 bytes  | 4 bytes  | 4 bytes  |   ...   |   ...    |   ...    |
///```
/// For simplicity, we use little-endian u32 to encode the length; as a later improvement,
/// we can use a platform-independent type (usize) and add checks to allow parsing of the
/// byte sequence, regardless of the platform used when encoding.
#[derive(Debug, PartialEq)]
pub struct Entry {
    pub(crate) deleted: bool,
    pub(crate) key: Vec<u8>,
    pub(crate) value: Vec<u8>,
}

impl Entry {
    pub fn from(key: &[u8], value: &[u8], deleted: bool) -> Self {
        Self {
            key: key.to_vec(),
            value: value.to_vec(),
            deleted,
        }
    }

    /// Encodes the key/value pair into a byte sequence.
    pub fn encode(&self) -> Vec<u8> {
        let mut encoded = [
            (self.key.len() as u32).to_le_bytes().as_slice(),
            (self.value.len() as u32).to_le_bytes().as_slice(),
            &[self.deleted.into()],
            self.key.as_slice(),
            self.value.as_slice(),
        ]
        .concat();
        encoded.splice(0..0, crc32fast::hash(&encoded).to_le_bytes());
        encoded
    }

    /// Decodes from a byte stream to construct a key/value pair.
    pub fn decode<R: Read>(io: &mut R) -> Result<Option<Self>> {
        let mut header = [0u8; 13];
        let header_length = io.read(&mut header)?;
        match header_length {
            0 => return Ok(None),
            1..12 => return Err(ErrorKind::UnexpectedEof.into()),
            _ => (),
        }
        let checksum = u32::from_le_bytes(header[0..4].try_into().unwrap());
        let key_len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        let value_len = u32::from_le_bytes(header[8..12].try_into().unwrap()) as usize;
        let deleted = header[12] == 1;
        let mut body = vec![0u8; key_len + value_len];
        io.read_exact(&mut body)?;
        let key = body[0..key_len].to_owned();
        let value = body[key_len..key_len + value_len].to_owned();
        if crc32fast::hash(&[&header[4..], &body].concat()) == checksum {
            Ok(Some(Self {
                deleted,
                key,
                value,
            }))
        } else {
            Err(ErrorKind::InvalidData.into())
        }
    }
}

#[cfg(test)]
mod test {
    use super::Entry;
    use std::io::Cursor;

    static KEY_BYTES: &[u8; 2] = &[107, 49];
    static VAL_BYTES: &[u8; 3] = &[120, 120, 120];

    #[test]
    fn test_entry() {
        // Test encoding Entry from in-memory k-v bytes.
        assert_eq!(
            Entry::from(KEY_BYTES, VAL_BYTES, false).encode(),
            [
                0xe9, 0xec, 0x4d, 0x9e, 2, 0, 0, 0, 3, 0, 0, 0, 0, 107, 49, 120, 120, 120
            ],
        );
        assert_eq!(
            Entry::from(KEY_BYTES, &[], true).encode(),
            [0x4c, 0xd0, 0xfe, 0xe5, 2, 0, 0, 0, 0, 0, 0, 0, 1, 107, 49],
        );
        // Test decoding Entry from IO bytes
        let mut cursor = Cursor::new([
            0xe9, 0xec, 0x4d, 0x9e, 2, 0, 0, 0, 3, 0, 0, 0, 0, 107, 49, 120, 120, 120,
        ]);
        assert_eq!(
            Entry::decode(&mut cursor).unwrap().unwrap(),
            Entry::from(KEY_BYTES, VAL_BYTES, false),
        );
    }
}
