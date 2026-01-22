use crate::types::{IndexedItem, ItemType, SearchResult};
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use std::fs;
use std::path::Path;

/// File extensions that are searchable for content
const SEARCHABLE_EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "rst", "log",
    "py", "rs", "js", "ts", "jsx", "tsx", "java", "c", "cpp", "h", "hpp", "cs",
    "go", "rb", "php", "swift", "kt", "scala", "lua", "pl", "sh", "bash", "zsh",
    "html", "htm", "css", "scss", "sass", "less",
    "json", "yaml", "yml", "toml", "xml", "csv",
    "sql", "graphql",
    "dockerfile", "makefile", "cmake",
    "gitignore", "env", "ini", "cfg", "conf", "config",
];

/// Search engine using nucleo for fuzzy matching
pub struct SearchEngine {
    matcher: Matcher,
}

impl Default for SearchEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchEngine {
    pub fn new() -> Self {
        Self {
            matcher: Matcher::new(Config::DEFAULT),
        }
    }

    /// Perform fuzzy search on items and return ranked results
    /// If query starts with '%', performs content search instead
    pub fn search(&mut self, query: &str, items: &[IndexedItem], limit: usize) -> Vec<SearchResult> {
        // Check for content search prefix
        if let Some(content_query) = query.strip_prefix('%') {
            if content_query.len() >= 2 {
                return self.search_content(content_query, items, limit);
            }
            // Query too short for content search, return empty
            return Vec::new();
        }

        if query.is_empty() {
            // Return items sorted by launch count
            let mut results: Vec<SearchResult> = items
                .iter()
                .map(|item| SearchResult::new(item.clone(), item.launch_count))
                .collect();
            results.sort_by(|a, b| b.score.cmp(&a.score));
            results.truncate(limit);
            return results;
        }

        let pattern = Pattern::new(
            query,
            CaseMatching::Ignore,
            Normalization::Smart,
            AtomKind::Fuzzy,
        );

        let mut results: Vec<SearchResult> = Vec::new();
        let mut haystack_buf = Vec::new();
        let mut indices_buf = Vec::new();

        for item in items {
            // Build searchable text: name + keywords
            let searchable = if let Some(ref keywords) = item.keywords {
                format!("{} {}", item.name, keywords)
            } else {
                item.name.clone()
            };

            haystack_buf.clear();
            let haystack = Utf32Str::new(&searchable, &mut haystack_buf);

            if let Some(base_score) = pattern.score(haystack, &mut self.matcher) {
                // Get match indices
                indices_buf.clear();
                pattern.indices(haystack, &mut self.matcher, &mut indices_buf);

                // Filter indices to only those within the name (not keywords)
                let name_len = item.name.chars().count();
                let match_indices: Vec<usize> = indices_buf
                    .iter()
                    .map(|&i| i as usize)
                    .filter(|&i| i < name_len)
                    .collect();

                let final_score = self.calculate_score(base_score as u32, query, item);
                results.push(SearchResult::with_matches(item.clone(), final_score, match_indices));
            }
        }

        // Sort by score descending
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(limit);
        results
    }

    /// Search file contents for a string
    fn search_content(&self, query: &str, items: &[IndexedItem], limit: usize) -> Vec<SearchResult> {
        let query_lower = query.to_lowercase();
        let mut results: Vec<SearchResult> = Vec::new();

        for item in items {
            // Only search files, not apps
            if item.item_type != ItemType::File {
                continue;
            }

            // Check if file extension is searchable
            let path = Path::new(&item.path);
            let is_searchable = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| SEARCHABLE_EXTENSIONS.contains(&e.to_lowercase().as_str()))
                .unwrap_or(false);

            // Also allow files without extension (like Makefile, Dockerfile)
            let is_searchable = is_searchable || path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| {
                    let n_lower = n.to_lowercase();
                    n_lower == "makefile" || n_lower == "dockerfile" || n_lower == "readme"
                })
                .unwrap_or(false);

            if !is_searchable {
                continue;
            }

            // Try to read and search file content
            if let Ok(content) = fs::read_to_string(&item.path) {
                // Limit content size to avoid huge files
                let content_to_search = if content.len() > 1_000_000 {
                    &content[..1_000_000]
                } else {
                    &content
                };

                let content_lower = content_to_search.to_lowercase();
                if content_lower.contains(&query_lower) {
                    // Count occurrences for scoring
                    let count = content_lower.matches(&query_lower).count();
                    let score = (count as u32).min(100) + 10; // Cap at 110

                    results.push(SearchResult::new(item.clone(), score));

                    // Early exit if we have enough results
                    if results.len() >= limit * 2 {
                        break;
                    }
                }
            }
        }

        // Sort by score descending
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(limit);
        results
    }

    /// Calculate the final score with bonuses
    fn calculate_score(&self, base_score: u32, query: &str, item: &IndexedItem) -> u32 {
        let mut score = base_score;
        let name_lower = item.name.to_lowercase();
        let query_lower = query.to_lowercase();

        // Exact prefix match: +100 points
        if name_lower.starts_with(&query_lower) {
            score += 100;
        }
        // Exact substring match: +50 points
        else if name_lower.contains(&query_lower) {
            score += 50;
        }

        // Recent launch (within 24h): +30 points
        if let Some(last_launched) = item.last_launched {
            let now = chrono::Utc::now().timestamp();
            let day_seconds = 24 * 60 * 60;
            if now - last_launched < day_seconds {
                score += 30;
            }
        }

        // Frequent launch (>10 times): +20 points
        if item.launch_count > 10 {
            score += 20;
        }

        // App vs file: Apps get +10 points
        if item.item_type == ItemType::App {
            score += 10;
        }

        score
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_search_empty_query() {
        let mut engine = SearchEngine::new();
        let items = vec![
            IndexedItem::new_app("Notepad".to_string(), "C:\\Windows\\notepad.exe".to_string()),
            IndexedItem::new_app("Calculator".to_string(), "C:\\Windows\\calc.exe".to_string()),
        ];
        let results = engine.search("", &items, 10);
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn test_search_fuzzy() {
        let mut engine = SearchEngine::new();
        let items = vec![
            IndexedItem::new_app("Notepad".to_string(), "C:\\Windows\\notepad.exe".to_string()),
            IndexedItem::new_app("Calculator".to_string(), "C:\\Windows\\calc.exe".to_string()),
        ];
        let results = engine.search("note", &items, 10);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].item.name, "Notepad");
    }
}
