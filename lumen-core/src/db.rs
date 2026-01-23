use crate::types::{IndexedItem, ItemType};
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::PathBuf;

/// Database wrapper for the Lumen index
pub struct Database {
    conn: Connection,
}

impl Database {
    /// Open or create the database at the default location
    pub fn open_default() -> Result<Self> {
        let path = Self::default_path()?;
        Self::open(&path)
    }

    /// Get the default database path
    pub fn default_path() -> Result<PathBuf> {
        let dirs = directories::ProjectDirs::from("com", "lumen", "Lumen")
            .ok_or_else(|| anyhow::anyhow!("Could not determine data directory"))?;
        let data_dir = dirs.data_dir();
        std::fs::create_dir_all(data_dir)?;
        Ok(data_dir.join("lumen.db"))
    }

    /// Open or create the database at a specific path
    pub fn open(path: &PathBuf) -> Result<Self> {
        let conn = Connection::open(path)?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    /// Initialize the database schema
    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS items (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                path TEXT NOT NULL UNIQUE,
                item_type TEXT NOT NULL,
                icon_path TEXT,
                launch_count INTEGER DEFAULT 0,
                last_launched INTEGER,
                last_indexed INTEGER,
                keywords TEXT
            );

            CREATE TABLE IF NOT EXISTS metadata (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_items_name ON items(name);
            CREATE INDEX IF NOT EXISTS idx_items_launch_count ON items(launch_count DESC);
            "#,
        )?;
        Ok(())
    }

    /// Insert or update an item
    pub fn upsert_item(&self, item: &IndexedItem) -> Result<i64> {
        self.conn.execute(
            r#"
            INSERT INTO items (name, path, item_type, icon_path, launch_count, last_launched, last_indexed, keywords)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT(path) DO UPDATE SET
                name = excluded.name,
                item_type = excluded.item_type,
                icon_path = excluded.icon_path,
                last_indexed = excluded.last_indexed,
                keywords = excluded.keywords
            "#,
            params![
                item.name,
                item.path,
                item.item_type.as_str(),
                item.icon_path,
                item.launch_count,
                item.last_launched,
                item.last_indexed,
                item.keywords,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Get all items from the database
    pub fn get_all_items(&self) -> Result<Vec<IndexedItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, path, item_type, icon_path, launch_count, last_launched, last_indexed, keywords FROM items",
        )?;

        let items = stmt
            .query_map([], |row| {
                Ok(IndexedItem {
                    id: Some(row.get(0)?),
                    name: row.get(1)?,
                    path: row.get(2)?,
                    item_type: ItemType::from_str(&row.get::<_, String>(3)?).unwrap_or(ItemType::File),
                    icon_path: row.get(4)?,
                    launch_count: row.get(5)?,
                    last_launched: row.get(6)?,
                    last_indexed: row.get(7)?,
                    keywords: row.get(8)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(items)
    }

    /// Search items by name (simple prefix/substring match for initial filtering)
    pub fn search_items(&self, query: &str, limit: usize) -> Result<Vec<IndexedItem>> {
        if query.is_empty() {
            // Return top items by launch count
            let mut stmt = self.conn.prepare(
                "SELECT id, name, path, item_type, icon_path, launch_count, last_launched, last_indexed, keywords
                 FROM items ORDER BY launch_count DESC LIMIT ?1",
            )?;
            let items = stmt
                .query_map([limit], |row| {
                    Ok(IndexedItem {
                        id: Some(row.get(0)?),
                        name: row.get(1)?,
                        path: row.get(2)?,
                        item_type: ItemType::from_str(&row.get::<_, String>(3)?).unwrap_or(ItemType::File),
                        icon_path: row.get(4)?,
                        launch_count: row.get(5)?,
                        last_launched: row.get(6)?,
                        last_indexed: row.get(7)?,
                        keywords: row.get(8)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(items);
        }

        // For non-empty queries, get all items for fuzzy matching
        // The actual fuzzy matching happens in the search engine
        self.get_all_items()
    }

    /// Update launch statistics for an item
    pub fn record_launch(&self, path: &str) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        self.conn.execute(
            "UPDATE items SET launch_count = launch_count + 1, last_launched = ?1 WHERE path = ?2",
            params![now, path],
        )?;
        Ok(())
    }

    /// Get an item by path
    pub fn get_item_by_path(&self, path: &str) -> Result<Option<IndexedItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, path, item_type, icon_path, launch_count, last_launched, last_indexed, keywords
             FROM items WHERE path = ?1",
        )?;

        let item = stmt
            .query_row([path], |row| {
                Ok(IndexedItem {
                    id: Some(row.get(0)?),
                    name: row.get(1)?,
                    path: row.get(2)?,
                    item_type: ItemType::from_str(&row.get::<_, String>(3)?).unwrap_or(ItemType::File),
                    icon_path: row.get(4)?,
                    launch_count: row.get(5)?,
                    last_launched: row.get(6)?,
                    last_indexed: row.get(7)?,
                    keywords: row.get(8)?,
                })
            })
            .optional()?;

        Ok(item)
    }

    /// Delete items that haven't been indexed since a given timestamp
    pub fn cleanup_stale_items(&self, before_timestamp: i64) -> Result<usize> {
        let deleted = self.conn.execute(
            "DELETE FROM items WHERE last_indexed < ?1",
            params![before_timestamp],
        )?;
        Ok(deleted)
    }

    /// Get the count of all items
    pub fn count_items(&self) -> Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))?;
        Ok(count as usize)
    }

    /// Set a metadata value
    pub fn set_metadata(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO metadata (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Get a metadata value
    pub fn get_metadata(&self, key: &str) -> Result<Option<String>> {
        let value = self
            .conn
            .query_row(
                "SELECT value FROM metadata WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value)
    }

    /// Set the last indexed timestamp
    pub fn set_last_indexed_time(&self, timestamp: i64) -> Result<()> {
        self.set_metadata("last_indexed_time", &timestamp.to_string())
    }

    /// Get the last indexed timestamp
    pub fn get_last_indexed_time(&self) -> Result<Option<i64>> {
        match self.get_metadata("last_indexed_time")? {
            Some(s) => Ok(s.parse().ok()),
            None => Ok(None),
        }
    }

    /// Check if a file path exists in the database and when it was last indexed
    pub fn get_item_indexed_time(&self, path: &str) -> Result<Option<i64>> {
        let result = self
            .conn
            .query_row(
                "SELECT last_indexed FROM items WHERE path = ?1",
                [path],
                |row| row.get(0),
            )
            .optional()?;
        Ok(result)
    }

    /// Check if we should re-index a file based on its modification time
    pub fn needs_reindex(&self, path: &str, file_mtime: i64) -> Result<bool> {
        match self.get_item_indexed_time(path)? {
            Some(last_indexed) => Ok(file_mtime > last_indexed),
            None => Ok(true), // New file, needs indexing
        }
    }

    /// Delete a single item by path
    pub fn delete_item(&self, path: &str) -> Result<bool> {
        let deleted = self.conn.execute("DELETE FROM items WHERE path = ?1", [path])?;
        Ok(deleted > 0)
    }
}
