use std::io::Result;

use crate::metadata::{Row, Table};
use crate::storage::{Store, StoreSetMode};

/// Logical container used to organise database objects e.g. tables, views, indices etc.
/// You might be familiar with this from PostgreSQL, or the term `database` from MySQL.
/// 
/// For now, this structure supports only CRUD-like operations on a table, using the
/// table's primary key. In the future, we might support point and range queries using
/// other columns in the table.
pub struct Schema {
    store: Store,
}

impl Schema {
    pub fn open(filename: &str) -> Result<Self> {
        Ok(Self {store: Store::open(filename)?})
    }

    pub fn close(self) {}

    pub fn delete(&mut self, table: &Table, row: &Row) -> Result<bool> {
        self.store.delete(&row.encode_key(table))
    }

    pub fn insert(&mut self, table: &Table, row: &Row) -> Result<bool> {
        self.store.set_ex(
            &row.encode_key(table),
            &row.encode_value(table),
            StoreSetMode::Insert,
        )
    }

    // The parameters used here defer from the reference's implementation (i.e. we use a key
    // instead of the actual row) because the borrow checker makes it awkward to pass in a
    // mutable reference (on the row) that's partially held immutably by the schema.
    // The downside here is now we keep allocating new rows per select; this can later be
    // optimized (on the entire codebase actually).
    pub fn select<'s>(&'s self, table: &'s Table, key: &'s [u8]) -> Result<Option<Row<'s>>> {
         match self.store.get(key)? {
            Some(bytes) => {
                let mut row = table.new_row();
                row.decode_key(table, key)?;
                row.decode_value(table, bytes)?;
                Ok(Some(row))
            }
            None => Ok(None)
         }
    }

    pub fn update(&mut self, table: &Table, row: &Row) -> Result<bool> {
        self.store.set_ex(
            &row.encode_key(table),
            &row.encode_value(table),
            StoreSetMode::Update,
        )
    }

    pub fn upsert(&mut self, table: &Table, row: &Row) -> Result<bool> {
        self.store.set(&row.encode_key(table), &row.encode_value(table))
    }
}

#[cfg(test)]
mod test {
    use std::fs::remove_file;

    use super::Schema;

    use crate::metadata::{Cell, Column, ColumnType, Row, Table};

    #[test]
    fn test_table_by_pk() {
        let store_file_name = ".test_schema_db";
        let mut schema = Schema::open(store_file_name).unwrap();
        let table = Table::new(
            "link",
            vec![
                Column::new("time", ColumnType::I64),
                Column::new("src", ColumnType::String),
                Column::new("dst", ColumnType::String),
            ],
            vec![1, 2],
        );
        let mut row = Row(vec![Cell::I64(123), Cell::String("a"), Cell::String("b")]);
        let key = row.encode_key(&table);
        let value = row.encode_value(&table);
        row.decode_key(&table, &key).unwrap();
        row.decode_value(&table, &value).unwrap();

        assert!(schema.select(&table, &key).unwrap().is_none());
        assert!(schema.insert(&table, &row).unwrap());
        assert_eq!(schema.select(&table, &key).unwrap().unwrap(), row);
        row.0[0] = Cell::I64(456);
        assert!(schema.update(&table, &row).unwrap());
        assert_eq!(schema.select(&table, &key).unwrap().unwrap(), row);
        assert!(schema.delete(&table, &row).unwrap());
        assert!(schema.select(&table, &key).unwrap().is_none());

        // Remove file at the end
        remove_file(store_file_name).unwrap();
    }
}
