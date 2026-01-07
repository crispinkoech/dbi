use std::io::{ErrorKind, Result};

/// Represents a table i.e. a collection of columns logically related to each other.
pub struct Table<'t> {
    name: &'t str,
    columns: Vec<Column<'t>>,
    primary_keys: Vec<u8>,
}

impl<'t> Table<'t> {
    pub fn new(name: &'t str, columns: Vec<Column<'t>>, primary_keys: Vec<u8>) -> Self {
        Self {
            name,
            columns,
            primary_keys,
        }
    }

    /// We pre-allocate the row with `Cell::Null`s to make later encoding and decoding
    /// simpler i.e. the predefined location of each column/cell in the row is set prior.
    /// Care must thus be taken when encoding/decoding rows to ensure that the correct
    /// bytes are set after initialization.
    pub fn new_row(&self) -> Row<'_> {
        Row(vec![Cell::Null; self.columns.len()])
    }
}

/// Self-descriptive, isn't it?
#[derive(PartialEq)]
pub struct Column<'c> {
    name: &'c str,
    column_type: ColumnType,
}

impl<'c> Column<'c> {
    pub fn new(name: &'c str, column_type: ColumnType) -> Self {
        Self { name, column_type }
    }
}

/// Reduntant type to represent the column type. We can do away with this if we change
/// the layout of Cells i.e. use a struct with a type and value/data field.
#[derive(PartialEq)]
#[repr(u8)]
pub enum ColumnType {
    Null = 0,
    I64 = 1,
    String = 2,
}

/// Represents a sequence of columns for each row
#[derive(Debug, PartialEq)]
pub struct Row<'r>(pub(crate) Vec<Cell<'r>>);

impl<'r> Row<'r> {
    // When encoding the key, we add `table.name` as well as `0xOO` to help distinguish
    // keys for separate tables. In the future, it might be more beneficial to use a unique
    // id for each table, that we then append at the start of they key.
    pub fn encode_key(&self, table: &Table) -> Vec<u8> {
        let mut key = vec![];
        key.extend_from_slice(table.name.as_bytes());
        key.push(0x00);
        for position in &table.primary_keys {
            key.extend(self.0[(*position) as usize].encode());
        }
        key
    }

    pub fn encode_value(&self, table: &Table) -> Vec<u8> {
        let mut value = vec![];
        self.0.iter().enumerate().for_each(|(i, cell)| {
            if !table.primary_keys.contains(&(i as u8)) {
                value.extend(cell.encode());
            }
        });
        value
    }

    // We remember to chunk out the `table.name` + `0x00` from the key.
    pub fn decode_key(&mut self, table: &Table, key: &'r [u8]) -> Result<()> {
        if let Some(index) = key.iter().position(|b| *b == 0x00) {
            let (_, key) = key.split_at(index);
            self.decode(&key[1..], &table.primary_keys)
        } else {
            Err(ErrorKind::InvalidInput.into())
        }
    }

    pub fn decode_value(&mut self, table: &Table, value: &'r [u8]) -> Result<()> {
        let indices =
            table
                .columns
                .iter()
                .enumerate()
                .fold(vec![], |mut acc, (i, ..)| {
                    let i = i as u8;
                    if !table.primary_keys.contains(&i) {
                        acc.push(i)
                    }
                    acc
                });
        self.decode(value, &indices)
    }

    // Internal function for decoding keys/values.
    fn decode(&mut self, key: &'r [u8], indices: &[u8]) -> Result<()> {
        let mut remaining_bytes = key;
        for i in indices {
            (self.0[(*i) as usize], remaining_bytes) = Cell::decode(remaining_bytes)?;
        }
        if remaining_bytes.is_empty() {
            Ok(())
        } else {
            Err(ErrorKind::InvalidInput.into())
        }
    }
}

/// Represents a single field in a row/tuple, as well as the data type for said field.
/// When encoding and decoding, we rely on the following format:
/// ```text
/// | type   | data |
/// | 1 byte | ...  |
/// ```
/// For fixed width types such as integers, the data field's length will typically be the
/// type's length (e.g. 8 bytes for u64/i64) and as such, we don't need to store a length
/// header separately.
///
/// For variable-length data (such as strings), the length is placed at the
/// start of the data section:
/// ```text
/// | length  | content |
/// | 4 bytes | ...     |
/// ```
///
/// It is wasteful to store the type field at the start of the cell, considering the fact
/// that the caller might already know the type (based on the table schema). Changing the
/// cell to not store this makes the implementation a bit awkward however; perhaps I can
/// improve on this in the future.
#[derive(Clone, Debug, PartialEq)]
#[repr(u8)]
pub enum Cell<'c> {
    Null = 0,
    I64(i64) = 1,
    String(&'c str) = 2,
}

impl<'c> Cell<'c> {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Null => {
                vec![0]
            }
            Self::I64(c) => {
                let mut payload = vec![1];
                payload.extend_from_slice(&c.to_le_bytes());
                payload
            }
            Self::String(c) => {
                let mut payload = vec![2];
                let cell_bytes = c.as_bytes();
                payload.extend_from_slice(&(cell_bytes.len() as u32).to_le_bytes());
                payload.extend_from_slice(cell_bytes);
                payload
            }
        }
    }

    pub fn decode(bytes: &'c [u8]) -> Result<(Self, &'c [u8])> {
        match bytes[0] {
            0 => Ok((Self::Null, &bytes[1..])),
            1 => {
                // 1 byte + 8 bytes for i46
                if bytes.len() < (1 + 8) {
                    return Err(ErrorKind::InvalidData.into());
                }
                let cell = i64::from_le_bytes(bytes[1..9].try_into().unwrap());
                Ok((Self::I64(cell), &bytes[9..]))
            }
            2 => {
                // 1 byte + 4 bytes for length
                let header_len = 5;
                if bytes.len() < header_len {
                    return Err(ErrorKind::InvalidData.into());
                }
                let str_len =
                    u32::from_le_bytes(bytes[1..header_len].try_into().unwrap()) as usize;
                if bytes.len() < (header_len + str_len) {
                    return Err(ErrorKind::InvalidData.into());
                }
                if let Ok(cell) =
                    str::from_utf8(&bytes[header_len..(header_len + str_len)])
                {
                    Ok((Self::String(cell), &bytes[(header_len + str_len)..]))
                } else {
                    Err(ErrorKind::InvalidData.into())
                }
            }
            _ => unimplemented!(),
        }
    }
}

#[cfg(test)]
mod test {
    use super::{Cell, Column, ColumnType, Row, Table};

    #[test]
    fn test_row() {
        let table = Table::new(
            "link",
            vec![
                Column::new("time", ColumnType::I64),
                Column::new("src", ColumnType::String),
                Column::new("dst", ColumnType::String),
            ],
            vec![1, 2],
        );

        let row = Row(vec![Cell::I64(123), Cell::String("a"), Cell::String("b")]);
        let key = &[108, 105, 110, 107, 0, 2, 1, 0, 0, 0, 97, 2, 1, 0, 0, 0, 98];
        let value = &[1, 123, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(key.to_vec(), row.encode_key(&table));
        assert_eq!(value.to_vec(), row.encode_value(&table));

        let mut decoded = table.new_row();
        decoded.decode_key(&table, key).unwrap();
        decoded.decode_value(&table, value).unwrap();
        assert_eq!(row, decoded);
    }

    #[test]
    fn test_cell() {
        let cell = Cell::I64(-2);
        let data = &[0x1, 0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
        assert_eq!(cell.encode(), data);
        let (decoded, remaining) = Cell::decode(data).unwrap();
        assert_eq!(decoded, cell);
        assert_eq!(remaining, &[]);

        let cell = Cell::String("asdf");
        let data = &[0x2, 0x4, 0x00, 0x00, 0x00, 0x61, 0x73, 0x64, 0x66];
        assert_eq!(cell.encode(), data);
        let (decoded, remaining) = Cell::decode(data).unwrap();
        assert_eq!(decoded, cell);
        assert_eq!(remaining, &[]);
    }
}
