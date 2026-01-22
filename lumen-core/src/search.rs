use crate::types::{IndexedItem, ItemType, SearchResult};
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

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
    pub fn search(&mut self, query: &str, items: &[IndexedItem], limit: usize) -> Vec<SearchResult> {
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
                let final_score = self.calculate_score(base_score as u32, query, item);
                results.push(SearchResult::new(item.clone(), final_score));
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
