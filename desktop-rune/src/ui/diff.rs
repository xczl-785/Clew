//! Pure Unified Diff rows used by the native Changes view.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum DiffKind {
    Chunk,
    Add,
    Del,
    Context,
    Meta,
}

pub(super) struct DiffRow<'a> {
    pub(super) text: &'a str,
    pub(super) kind: DiffKind,
    pub(super) before: Option<usize>,
    pub(super) after: Option<usize>,
}

fn range(text: &str, sign: char) -> Option<(usize, usize)> {
    let text = text.strip_prefix(sign)?;
    match text.split_once(',') {
        Some((first, length)) => Some((first.parse().ok()?, length.parse().ok()?)),
        None => Some((text.parse().ok()?, 1)),
    }
}

pub(super) fn visible_diff(patch: &str) -> Vec<DiffRow<'_>> {
    let (mut before, mut after, mut old_left, mut new_left) = (0usize, 0usize, 0usize, 0usize);
    let mut rows = Vec::new();
    for text in patch.split_terminator('\n') {
        let mut row = DiffRow {
            text,
            kind: DiffKind::Meta,
            before: None,
            after: None,
        };
        if let Some(hunk) = text
            .strip_prefix("@@ ")
            .and_then(|s| s.split_once(" @@"))
            .map(|(left, _)| left)
            && let Some((old, new)) = hunk.split_once(' ')
            && let (Some((old_start, old_count)), Some((new_start, new_count))) =
                (range(old, '-'), range(new, '+'))
        {
            (before, old_left, after, new_left) = (old_start, old_count, new_start, new_count);
            row.kind = DiffKind::Chunk;
        } else if text.starts_with('+') && new_left > 0 {
            row.kind = DiffKind::Add;
            row.after = Some(after);
            after = after.saturating_add(1);
            new_left -= 1;
        } else if text.starts_with('-') && old_left > 0 {
            row.kind = DiffKind::Del;
            row.before = Some(before);
            before = before.saturating_add(1);
            old_left -= 1;
        } else if text.starts_with(' ') && old_left > 0 && new_left > 0 {
            row.kind = DiffKind::Context;
            row.before = Some(before);
            row.after = Some(after);
            before = before.saturating_add(1);
            after = after.saturating_add(1);
            old_left -= 1;
            new_left -= 1;
        }
        rows.push(row);
    }
    if let Some(first) = rows.iter().position(|r| r.kind == DiffKind::Chunk) {
        let mut i = 0;
        rows.retain(|r| {
            let show = i >= first
                || !["diff --git ", "index ", "--- ", "+++ "]
                    .iter()
                    .any(|p| r.text.starts_with(p));
            i += 1;
            show
        });
    }
    rows
}
