use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static CACHE_INSTANCE: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceCompleteness {
    Complete,
    Unknown,
    Truncated,
}

#[derive(Debug, Clone)]
pub struct PageInput {
    pub url: String,
    pub title: Option<String>,
    pub text: String,
    pub acquired_at: Option<String>,
    pub warnings: Vec<String>,
    pub completeness: SourceCompleteness,
}

#[derive(Debug)]
pub struct CachedPage {
    pub doc_ref: String,
    pub url: String,
    pub title: Option<String>,
    pub text: String,
    pub acquired_at: Option<String>,
    pub warnings: Vec<String>,
    pub completeness: SourceCompleteness,
}

#[derive(Debug, Clone, Copy)]
pub struct CacheLimits {
    pub max_page_bytes: usize,
    pub max_total_bytes: usize,
    pub max_pages: usize,
}

impl Default for CacheLimits {
    fn default() -> Self {
        Self {
            max_page_bytes: 2 * 1024 * 1024,
            max_total_bytes: 16 * 1024 * 1024,
            max_pages: 64,
        }
    }
}

struct CacheEntry {
    page: Arc<CachedPage>,
    last_used: u64,
}

/// One running Session owns this cache; restored Sessions use a different scope.
pub struct SessionWebCache {
    reference_prefix: String,
    limits: CacheLimits,
    pages: HashMap<String, CacheEntry>,
    resident_bytes: usize,
    next_id: u64,
    clock: u64,
}

impl SessionWebCache {
    pub fn new(scope: impl Into<String>) -> Self {
        Self::with_limits(scope, CacheLimits::default())
    }

    pub fn with_limits(scope: impl Into<String>, limits: CacheLimits) -> Self {
        let scope = scope.into();
        let instance = CACHE_INSTANCE.fetch_add(1, Ordering::Relaxed);
        Self {
            reference_prefix: format!("web:{}:{scope}:{instance}:", scope.len()),
            limits,
            pages: HashMap::new(),
            resident_bytes: 0,
            next_id: 1,
            clock: 0,
        }
    }

    /// Install a new snapshot. An unsuccessful admission leaves every old reference usable.
    pub fn install(&mut self, input: PageInput) -> Result<Arc<CachedPage>, CacheError> {
        let bytes = input.text.len();
        if bytes > self.limits.max_page_bytes {
            return Err(CacheError::PageTooLarge);
        }
        let available_for_old = self
            .limits
            .max_total_bytes
            .checked_sub(bytes)
            .ok_or(CacheError::CapacityExceeded)?;
        if self.limits.max_pages == 0 {
            return Err(CacheError::CapacityExceeded);
        }
        let mut remaining_bytes = self.resident_bytes;
        let mut remaining_pages = self.pages.len();
        let mut candidates: Vec<_> = self
            .pages
            .iter()
            .filter(|(_, entry)| Arc::strong_count(&entry.page) == 1)
            .map(|(id, entry)| (id.clone(), entry.last_used, entry.page.text.len()))
            .collect();
        candidates.sort_unstable_by_key(|(_, used, _)| *used);
        let mut victims = Vec::new();
        for (id, _, size) in candidates {
            if remaining_bytes <= available_for_old && remaining_pages < self.limits.max_pages {
                break;
            }
            remaining_bytes -= size;
            remaining_pages -= 1;
            victims.push(id);
        }
        if remaining_bytes > available_for_old || remaining_pages >= self.limits.max_pages {
            return Err(CacheError::CapacityExceeded);
        }
        for id in victims {
            self.pages.remove(&id);
        }
        let doc_ref = format!("{}{}", self.reference_prefix, self.next_id);
        self.next_id += 1;
        self.clock += 1;
        let page = Arc::new(CachedPage {
            doc_ref: doc_ref.clone(),
            url: input.url,
            title: input.title,
            text: input.text,
            acquired_at: input.acquired_at,
            warnings: input.warnings,
            completeness: input.completeness,
        });
        self.pages.insert(
            doc_ref,
            CacheEntry {
                page: Arc::clone(&page),
                last_used: self.clock,
            },
        );
        self.resident_bytes = remaining_bytes + bytes;
        Ok(page)
    }

    /// The returned immutable page pins its cache entry until the reader drops it.
    pub fn get(&mut self, doc_ref: &str) -> Result<Arc<CachedPage>, CacheError> {
        let entry = self
            .pages
            .get_mut(doc_ref)
            .ok_or(CacheError::ExpiredReference)?;
        self.clock += 1;
        entry.last_used = self.clock;
        Ok(Arc::clone(&entry.page))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct PageWindow {
    pub offset: usize,
    pub text: String,
    pub next_offset: Option<usize>,
    pub total_chars: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PageMatch {
    pub offset: usize,
    pub context_offset: usize,
    pub context: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FindResult {
    pub matches: Vec<PageMatch>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheError {
    PageTooLarge,
    CapacityExceeded,
    ExpiredReference,
    InvalidOffset,
    InvalidLimit,
    EmptyPattern,
}

impl CachedPage {
    /// Offsets count Unicode scalar values, including newline characters, never UTF-8 bytes.
    pub fn window(&self, offset: usize, limit: usize) -> Result<PageWindow, CacheError> {
        if limit == 0 {
            return Err(CacheError::InvalidLimit);
        }
        let total_chars = self.text.chars().count();
        if offset > total_chars {
            return Err(CacheError::InvalidOffset);
        }
        let text: String = self.text.chars().skip(offset).take(limit).collect();
        let end = offset + text.chars().count();
        Ok(PageWindow {
            offset,
            text,
            next_offset: (end < total_chars).then_some(end),
            total_chars,
        })
    }

    /// Find non-overlapping literal matches; each context contains at most 160 characters.
    pub fn find(&self, pattern: &str, limit: usize) -> Result<FindResult, CacheError> {
        if pattern.is_empty() {
            return Err(CacheError::EmptyPattern);
        }
        if limit == 0 {
            return Err(CacheError::InvalidLimit);
        }
        let limit = limit.min(50);
        let mut matches = Vec::new();
        let mut previous_byte = 0;
        let mut offset = 0;
        for (byte, _) in self.text.match_indices(pattern) {
            if matches.len() == limit {
                return Ok(FindResult {
                    matches,
                    truncated: true,
                });
            }
            offset += self.text[previous_byte..byte].chars().count();
            previous_byte = byte;
            let context_offset = offset.saturating_sub(60);
            let context = self.text.chars().skip(context_offset).take(160).collect();
            matches.push(PageMatch {
                offset,
                context_offset,
                context,
            });
        }
        Ok(FindResult {
            matches,
            truncated: false,
        })
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
