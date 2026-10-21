//! Selection and viewport transitions for the diagnostic timeline.
//! Conversation/tool facts remain in their existing display projections.
use super::{ListState, Rect, ScrollViewport, TimelineItem};

pub(super) struct ObservationNavigation {
    pub(super) timeline: Vec<TimelineItem>,
    pub(super) selected_timeline: Option<usize>,
    pub(super) detail_scroll: ScrollViewport,
    pub(super) timeline_latest_region: Rect,
    pub(super) timeline_list: ListState,
    pub(super) timeline_follow: bool,
    pub(super) timeline_unread: usize,
}

impl ObservationNavigation {
    pub(super) fn new(timeline: Vec<TimelineItem>) -> Self {
        Self {
            timeline,
            selected_timeline: None,
            detail_scroll: ScrollViewport::new_following_tail(),
            timeline_latest_region: Rect::default(),
            timeline_list: ListState::default(),
            timeline_follow: true,
            timeline_unread: 0,
        }
    }
    pub(super) fn select_previous_timeline(&mut self) {
        if let Some(selected) = self.selected_timeline {
            self.select_timeline(selected.saturating_sub(1));
        }
    }

    pub(super) fn select_next_timeline(&mut self) {
        if self.timeline.is_empty() {
            return;
        }
        self.select_timeline(
            self.selected_timeline
                .map(|selected| (selected + 1).min(self.timeline.len() - 1))
                .unwrap_or(0),
        );
    }

    pub(super) fn select_timeline(&mut self, index: usize) {
        self.timeline_follow = false;
        if self.selected_timeline != Some(index) {
            self.selected_timeline = Some(index);
            self.detail_scroll.jump_to_start();
        }
    }

    pub(super) fn timeline_to_latest(&mut self) {
        self.timeline_follow = true;
        self.timeline_unread = 0;
        self.selected_timeline = self.timeline.len().checked_sub(1);
        self.detail_scroll.jump_to_start();
        self.timeline_latest_region = Rect::default();
    }
}
