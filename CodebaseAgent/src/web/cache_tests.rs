use super::*;

fn page(text: &str) -> CachedPage {
    CachedPage {
        doc_ref: "web:test:1".into(),
        url: "https://example.com".into(),
        title: None,
        text: text.into(),
        acquired_at: None,
        warnings: vec![],
        completeness: SourceCompleteness::Unknown,
    }
}

#[test]
fn unicode_windows_reconstruct_the_entire_long_single_line() {
    let source = "甲😀éabc".repeat(2000);
    let doc = page(&source);
    let mut offset = 0;
    let mut assembled = String::new();
    loop {
        let window = doc.window(offset, 37).unwrap();
        assert_eq!(window.offset, offset);
        assert_eq!(window.total_chars, source.chars().count());
        assembled.push_str(&window.text);
        match window.next_offset {
            Some(next) => {
                assert!(next > offset);
                offset = next;
            }
            None => break,
        }
    }
    assert_eq!(assembled, source);
}

fn input(text: &str) -> PageInput {
    PageInput {
        url: "https://example.com/page".into(),
        title: Some("Title".into()),
        text: text.into(),
        acquired_at: Some("2026-11-05".into()),
        warnings: vec!["source warning".into()],
        completeness: SourceCompleteness::Truncated,
    }
}

fn limits(bytes: usize, pages: usize) -> CacheLimits {
    CacheLimits {
        max_page_bytes: bytes,
        max_total_bytes: bytes,
        max_pages: pages,
    }
}

#[test]
fn independent_caches_never_accept_each_others_references_even_with_the_same_scope() {
    let mut first = SessionWebCache::new("session");
    let mut second = SessionWebCache::new("session");
    let old = first.install(input("old")).unwrap().doc_ref.clone();
    let new = second.install(input("new")).unwrap().doc_ref.clone();
    assert_ne!(old, new);
    assert_eq!(second.get(&old).unwrap_err(), CacheError::ExpiredReference);
}

#[test]
fn different_scopes_are_isolated() {
    let mut first = SessionWebCache::new("parent");
    let mut second = SessionWebCache::new("child");
    let old = first.install(input("parent text")).unwrap().doc_ref.clone();
    let own = second.install(input("child text")).unwrap().doc_ref.clone();
    assert_ne!(old, own);
    assert_eq!(second.get(&old).unwrap_err(), CacheError::ExpiredReference);
}

#[test]
fn installing_same_url_creates_distinct_immutable_snapshots_and_keeps_metadata() {
    let mut cache = SessionWebCache::new("session");
    let first = cache.install(input("old")).unwrap();
    let second = cache.install(input("new")).unwrap();
    assert_ne!(first.doc_ref, second.doc_ref);
    assert_eq!(first.text, "old");
    assert_eq!(second.title.as_deref(), Some("Title"));
    assert_eq!(second.acquired_at.as_deref(), Some("2026-11-05"));
    assert_eq!(second.warnings, ["source warning"]);
    assert_eq!(second.completeness, SourceCompleteness::Truncated);
}

#[test]
fn lru_access_preserves_recent_page_and_expired_ids_are_never_reused() {
    let mut cache = SessionWebCache::with_limits("session", limits(100, 2));
    let first = cache.install(input("one")).unwrap().doc_ref.clone();
    let second = cache.install(input("two")).unwrap().doc_ref.clone();
    drop(cache.get(&first).unwrap());
    let third = cache.install(input("three")).unwrap().doc_ref.clone();
    assert!(cache.get(&first).is_ok());
    assert_eq!(
        cache.get(&second).unwrap_err(),
        CacheError::ExpiredReference
    );
    assert!(cache.get(&third).is_ok());
    assert_ne!(second, third);
}

#[test]
fn byte_budget_counts_utf8_bytes_and_evicts_enough_pages() {
    let mut cache = SessionWebCache::with_limits("session", limits(9, 10));
    let first = cache.install(input("甲乙")).unwrap().doc_ref.clone();
    let second = cache.install(input("abc")).unwrap().doc_ref.clone();
    let third = cache.install(input("xyzq")).unwrap().doc_ref.clone();
    assert_eq!(cache.get(&first).unwrap_err(), CacheError::ExpiredReference);
    assert!(cache.get(&second).is_ok());
    assert!(cache.get(&third).is_ok());
    assert_eq!(cache.resident_bytes, 7);
}

#[test]
fn pinned_pages_remain_accounted_and_failed_admission_does_not_partially_evict() {
    let mut cache = SessionWebCache::with_limits("session", limits(9, 3));
    let first = cache.install(input("abc")).unwrap().doc_ref.clone();
    let pinned = cache.install(input("defghi")).unwrap();
    assert_eq!(
        cache.install(input("12345")).unwrap_err(),
        CacheError::CapacityExceeded
    );
    assert_eq!(cache.resident_bytes, 9);
    assert!(cache.get(&first).is_ok());
    assert_eq!(cache.get(&pinned.doc_ref).unwrap().text, "defghi");
    drop(pinned);
    assert!(cache.install(input("12345")).is_ok());
}

#[test]
fn oversized_page_is_rejected_before_eviction() {
    let mut cache = SessionWebCache::with_limits("session", limits(4, 1));
    let old = cache.install(input("1234")).unwrap().doc_ref.clone();
    assert_eq!(
        cache.install(input("12345")).unwrap_err(),
        CacheError::PageTooLarge
    );
    assert_eq!(cache.get(&old).unwrap().text, "1234");
}

#[test]
fn single_page_exceeding_total_budget_is_rejected_without_evicting() {
    let mut cache = SessionWebCache::with_limits(
        "session",
        CacheLimits {
            max_page_bytes: 100,
            max_total_bytes: 3,
            max_pages: 2,
        },
    );
    let old = cache.install(input("abc")).unwrap().doc_ref.clone();
    assert_eq!(
        cache.install(input("abcd")).unwrap_err(),
        CacheError::CapacityExceeded
    );
    assert!(cache.get(&old).is_ok());
}

#[test]
fn window_boundaries_are_explicit_and_empty_document_is_readable() {
    let doc = page("甲😀");
    assert_eq!(doc.window(1, 100).unwrap().text, "😀");
    let end = doc.window(2, 1).unwrap();
    assert_eq!(end.text, "");
    assert_eq!(end.next_offset, None);
    assert_eq!(doc.window(3, 1).unwrap_err(), CacheError::InvalidOffset);
    assert_eq!(doc.window(0, 0).unwrap_err(), CacheError::InvalidLimit);
    assert_eq!(page("").window(0, 1).unwrap().total_chars, 0);
}

#[test]
fn find_is_literal_uses_character_offsets_and_reaches_the_tail() {
    let doc = page(&format!("甲😀{}[a.b]尾", "x".repeat(1000)));
    let found = doc.find("[a.b]", 50).unwrap();
    assert_eq!(found.matches.len(), 1);
    assert_eq!(found.matches[0].offset, 1002);
    assert!(found.matches[0].context.contains("[a.b]尾"));
    assert!(found.matches[0].context.chars().count() <= 160);
    assert!(!found.truncated);
    assert!(doc.find("absent", 50).unwrap().matches.is_empty());
    assert_eq!(doc.find("", 50).unwrap_err(), CacheError::EmptyPattern);
    assert_eq!(doc.find("x", 0).unwrap_err(), CacheError::InvalidLimit);
}

#[test]
fn find_limit_reports_additional_matches_and_caps_at_fifty() {
    let doc = page(&"甲 ".repeat(51));
    let found = doc.find("甲", usize::MAX).unwrap();
    assert_eq!(found.matches.len(), 50);
    assert_eq!(found.matches[49].offset, 98);
    assert!(found.truncated);
    assert!(!page("甲甲").find("甲", 2).unwrap().truncated);
}

#[test]
fn mixed_fixture_windows_preserve_every_original_character() {
    let source = include_str!("../../tests/fixtures/web/mixed-page.txt");
    let doc = page(source);
    let mut text = String::new();
    let mut offset = 0;
    loop {
        let window = doc.window(offset, 17).unwrap();
        text.push_str(&window.text);
        match window.next_offset {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(text, source);
    assert_eq!(doc.find("[a.b]", 50).unwrap().matches.len(), 1);
    assert_eq!(doc.find("END_MARKER", 50).unwrap().matches.len(), 1);
}
