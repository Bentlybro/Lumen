use serde::{Deserialize, Serialize};

/// Type of indexed item
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemType {
    App,
    File,
}

impl ItemType {
    pub fn as_str(&self) -> &'static str {
        match self {
            ItemType::App => "app",
            ItemType::File => "file",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "app" => Some(ItemType::App),
            "file" => Some(ItemType::File),
            _ => None,
        }
    }
}

/// An item stored in the index database
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedItem {
    pub id: Option<i64>,
    pub name: String,
    pub path: String,
    pub item_type: ItemType,
    pub icon_path: Option<String>,
    pub launch_count: u32,
    pub last_launched: Option<i64>,
    pub last_indexed: i64,
    pub keywords: Option<String>,
}

impl IndexedItem {
    pub fn new_app(name: String, path: String) -> Self {
        Self {
            id: None,
            name,
            path,
            item_type: ItemType::App,
            icon_path: None,
            launch_count: 0,
            last_launched: None,
            last_indexed: chrono::Utc::now().timestamp(),
            keywords: None,
        }
    }

    pub fn new_file(name: String, path: String) -> Self {
        Self {
            id: None,
            name,
            path,
            item_type: ItemType::File,
            icon_path: None,
            launch_count: 0,
            last_launched: None,
            last_indexed: chrono::Utc::now().timestamp(),
            keywords: None,
        }
    }
}

/// A search result with score and match positions
#[derive(Debug, Clone)]
pub struct SearchResult {
    pub item: IndexedItem,
    pub score: u32,
    /// Indices of matched characters in the item name
    pub match_indices: Vec<usize>,
}

impl SearchResult {
    pub fn new(item: IndexedItem, score: u32) -> Self {
        Self { item, score, match_indices: Vec::new() }
    }

    pub fn with_matches(item: IndexedItem, score: u32, match_indices: Vec<usize>) -> Self {
        Self { item, score, match_indices }
    }
}
