//! A span edit: replace characters start..end of the sentence with `replacement`. Shared by spelling, the tagger and later tasks.

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}
