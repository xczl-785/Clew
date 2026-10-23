//! Cursor visibility transitions and synchronized render transactions.
use std::io::{self, Write};

use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};

pub(super) struct CursorBackend<B> {
    inner: B,
    drawing: bool,
    pending_show: bool,
    visible: Option<bool>,
    position: Option<Position>,
}

impl<B> CursorBackend<B> {
    pub fn new(inner: B) -> Self {
        Self {
            inner,
            drawing: false,
            pending_show: false,
            visible: None,
            position: None,
        }
    }

    pub fn begin_draw(&mut self) {
        self.drawing = true;
        self.pending_show = false;
    }

    pub fn end_draw(&mut self) {
        // On an error, never reveal the cursor at an unconfirmed position.
        self.pending_show = false;
        self.drawing = false;
    }

    fn invalidate_cursor(&mut self) {
        self.position = None;
        self.visible = None;
        self.pending_show = false;
    }
}

impl<B: Backend> Backend for CursorBackend<B> {
    type Error = B::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        let mut content = content.peekable();
        if content.peek().is_none() {
            return Ok(());
        }
        // Some terminals display intermediate moves even inside a synchronized
        // update. Only a real diff requires hiding before the backend paints.
        self.hide_cursor()?;
        self.position = None;
        let result = self.inner.draw(content);
        if result.is_err() {
            self.invalidate_cursor();
        }
        result
    }
    fn append_lines(&mut self, n: u16) -> Result<(), Self::Error> {
        if n == 0 {
            return Ok(());
        }
        self.hide_cursor()?;
        self.position = None;
        let result = self.inner.append_lines(n);
        if result.is_err() {
            self.invalidate_cursor();
        }
        result
    }
    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.pending_show = false;
        if self.visible != Some(false) {
            if let Err(error) = self.inner.hide_cursor() {
                self.invalidate_cursor();
                return Err(error);
            }
            self.visible = Some(false);
        }
        Ok(())
    }
    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        if self.drawing {
            // Ratatui 0.30 requests Show before MoveTo. Do not emit Show yet.
            self.pending_show = true;
            Ok(())
        } else {
            // Explicit restoration outside a frame must also work after leaving
            // the alternate screen, whose cursor state is terminal-owned.
            if let Err(error) = self.inner.show_cursor() {
                self.invalidate_cursor();
                return Err(error);
            }
            self.visible = Some(true);
            Ok(())
        }
    }
    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        match self.inner.get_cursor_position() {
            Ok(position) => {
                self.position = Some(position);
                Ok(position)
            }
            Err(error) => {
                self.invalidate_cursor();
                Err(error)
            }
        }
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        let position = position.into();
        if self.position != Some(position) {
            if let Err(error) = self.inner.set_cursor_position(position) {
                self.invalidate_cursor();
                return Err(error);
            }
            self.position = Some(position);
        }
        if self.pending_show {
            if self.visible != Some(true) {
                if let Err(error) = self.inner.show_cursor() {
                    self.invalidate_cursor();
                    return Err(error);
                }
                self.visible = Some(true);
            }
            self.pending_show = false;
        }
        Ok(())
    }
    fn clear(&mut self) -> Result<(), Self::Error> {
        self.hide_cursor()?;
        self.position = None;
        let result = self.inner.clear();
        if result.is_err() {
            self.invalidate_cursor();
        }
        result
    }
    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), Self::Error> {
        self.hide_cursor()?;
        self.position = None;
        let result = self.inner.clear_region(clear_type);
        if result.is_err() {
            self.invalidate_cursor();
        }
        result
    }
    fn size(&self) -> Result<Size, Self::Error> {
        self.inner.size()
    }
    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.inner.window_size()
    }
    fn flush(&mut self) -> Result<(), Self::Error> {
        let result = self.inner.flush();
        if result.is_err() {
            self.invalidate_cursor();
        }
        result
    }
}

/// Freeze presentation until both cell differences and the final cursor position
/// are ready. Empty diffs retain a stable editing cursor without hide/show/move.
/// Terminals without synchronized-output support ignore the mode sequences.
pub(super) fn draw_synchronized<B, F>(
    terminal: &mut ratatui::Terminal<CursorBackend<B>>,
    render: F,
) -> io::Result<()>
where
    B: Backend<Error = io::Error> + Write,
    F: FnOnce(&mut ratatui::Frame<'_>),
{
    use crossterm::{
        execute,
        terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate},
    };
    if let Err(error) = execute!(&mut terminal.backend_mut().inner, BeginSynchronizedUpdate) {
        terminal.backend_mut().invalidate_cursor();
        // A write/flush can fail after part of Begin reached the terminal.
        let _ = execute!(&mut terminal.backend_mut().inner, EndSynchronizedUpdate);
        return Err(error);
    }
    terminal.backend_mut().begin_draw();
    let result = terminal.draw(render).map(|_| ());
    if result.is_err() {
        // A failed diff or MoveTo must not expose an unconfirmed cursor position.
        let _ = terminal.hide_cursor();
    }
    terminal.backend_mut().end_draw();
    let end = execute!(&mut terminal.backend_mut().inner, EndSynchronizedUpdate);
    if end.is_err() {
        terminal.backend_mut().invalidate_cursor();
    }
    result.and(end)
}

// Terminal setup/style/cleanup commands retain their ordinary Write behavior.
impl<B: Write> Write for CursorBackend<B> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // Unclassified raw operations may move the cursor or switch screens.
        // Known synchronized-mode commands bypass this path in draw_synchronized.
        self.invalidate_cursor();
        self.inner.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        let result = self.inner.flush();
        if result.is_err() {
            self.invalidate_cursor();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[derive(Default)]
    struct Recording {
        bytes: Vec<u8>,
        flushes: usize,
        fail_flush: Option<usize>,
    }
    #[derive(Clone, Default)]
    struct Writer(std::rc::Rc<std::cell::RefCell<Recording>>);
    impl Write for Writer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.borrow_mut().bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            let mut recording = self.0.borrow_mut();
            recording.flushes += 1;
            if recording.fail_flush == Some(recording.flushes) {
                recording.fail_flush = None;
                return Err(io::Error::other("injected flush failure"));
            }
            Ok(())
        }
    }
    fn recording_terminal(
        writer: Writer,
    ) -> ratatui::Terminal<CursorBackend<ratatui::backend::CrosstermBackend<Writer>>> {
        ratatui::Terminal::with_options(
            CursorBackend::new(ratatui::backend::CrosstermBackend::new(writer)),
            ratatui::TerminalOptions {
                viewport: ratatui::Viewport::Fixed(ratatui::layout::Rect::new(0, 0, 80, 24)),
            },
        )
        .unwrap()
    }

    #[test]
    fn changed_frames_hide_before_paint_and_restore_only_after_position() {
        let writer = Writer::default();
        let mut terminal = recording_terminal(writer.clone());
        for number in 0..20 {
            draw_synchronized(&mut terminal, |frame| {
                frame.render_widget(
                    ratatui::widgets::Paragraph::new(format!("thinking {number}")),
                    frame.area(),
                );
                frame.set_cursor_position((4, 22));
            })
            .unwrap();
        }
        let bytes = String::from_utf8(writer.0.borrow().bytes.clone()).unwrap();
        assert_eq!(bytes.matches("\x1b[?25h").count(), 20);
        assert_eq!(bytes.matches("\x1b[?25l").count(), 20);
        assert_eq!(bytes.matches("\x1b[?2026h").count(), 20);
        assert_eq!(bytes.matches("\x1b[?2026l").count(), 20);
        for transaction in bytes.split("\x1b[?2026h").skip(1) {
            let end = transaction.find("\x1b[?2026l").unwrap();
            let position = transaction.rfind("\x1b[23;5H").unwrap();
            assert!(transaction.starts_with("\x1b[?25l"));
            assert!(position < end);
            if let Some(show) = transaction.find("\x1b[?25h") {
                assert!(position < show && show < end);
            }
        }
        // A settled answer / static frame must not restart terminal blinking.
        let start = writer.0.borrow().bytes.len();
        for _ in 0..20 {
            draw_synchronized(&mut terminal, |frame| {
                frame.render_widget(
                    ratatui::widgets::Paragraph::new("thinking 19"),
                    frame.area(),
                );
                frame.set_cursor_position((4, 22));
            })
            .unwrap();
        }
        let unchanged = String::from_utf8(writer.0.borrow().bytes[start..].to_vec()).unwrap();
        assert_eq!(unchanged, "\x1b[?2026h\x1b[?2026l".repeat(20));

        for _ in 0..2 {
            draw_synchronized(&mut terminal, |_| {}).unwrap();
        }
        draw_synchronized(&mut terminal, |frame| frame.set_cursor_position((8, 22))).unwrap();
        let bytes = String::from_utf8(writer.0.borrow().bytes.clone()).unwrap();
        assert_eq!(bytes.matches("\x1b[?25l").count(), 21);
        assert_eq!(bytes.matches("\x1b[?25h").count(), 21);
        assert!(bytes.rfind("\x1b[23;9H").unwrap() < bytes.rfind("\x1b[?25h").unwrap());
    }

    #[test]
    fn cursor_only_motion_and_hidden_frames_do_not_toggle_visibility() {
        let writer = Writer::default();
        let mut terminal = recording_terminal(writer.clone());
        draw_synchronized(&mut terminal, |frame| frame.set_cursor_position((4, 22))).unwrap();
        let start = writer.0.borrow().bytes.len();
        draw_synchronized(&mut terminal, |frame| frame.set_cursor_position((5, 22))).unwrap();
        let moved = String::from_utf8(writer.0.borrow().bytes[start..].to_vec()).unwrap();
        assert_eq!(moved, "\x1b[?2026h\x1b[23;6H\x1b[?2026l");
        draw_synchronized(&mut terminal, |_| {}).unwrap();
        let start = writer.0.borrow().bytes.len();
        for number in 0..4 {
            draw_synchronized(&mut terminal, |frame| {
                frame.render_widget(
                    ratatui::widgets::Paragraph::new(format!("hidden {number}")),
                    frame.area(),
                );
            })
            .unwrap();
        }
        let hidden = String::from_utf8(writer.0.borrow().bytes[start..].to_vec()).unwrap();
        assert!(!hidden.contains("\x1b[?25h"));
        assert!(!hidden.contains("\x1b[?25l"));
    }

    #[test]
    fn cursor_position_cache_is_invalidated_by_screen_and_raw_operations() {
        let writer = Writer::default();
        let mut backend =
            CursorBackend::new(ratatui::backend::CrosstermBackend::new(writer.clone()));
        backend.set_cursor_position((4, 22)).unwrap();
        let start = writer.0.borrow().bytes.len();
        backend.set_cursor_position((4, 22)).unwrap();
        assert_eq!(writer.0.borrow().bytes.len(), start);
        backend.clear().unwrap();
        assert!(backend.position.is_none());
        backend.set_cursor_position((4, 22)).unwrap();
        backend.clear_region(ClearType::AfterCursor).unwrap();
        assert!(backend.position.is_none());
        backend.set_cursor_position((4, 22)).unwrap();
        backend.append_lines(1).unwrap();
        assert!(backend.position.is_none());
        backend.set_cursor_position((4, 22)).unwrap();
        backend.write_all(b"\x1b[H").unwrap();
        assert!(backend.position.is_none());
        assert!(backend.visible.is_none());
        backend.set_cursor_position((4, 22)).unwrap();
        let next_flush = writer.0.borrow().flushes + 1;
        writer.0.borrow_mut().fail_flush = Some(next_flush);
        assert!(Backend::flush(&mut backend).is_err());
        assert!(backend.position.is_none());
        assert!(backend.visible.is_none());
        backend.set_cursor_position((4, 22)).unwrap();
        let bytes = String::from_utf8(writer.0.borrow().bytes.clone()).unwrap();
        assert_eq!(bytes.matches("\x1b[23;5H").count(), 6);
    }

    #[test]
    fn synchronization_errors_attempt_end_and_preserve_original_error() {
        for fail_flush in [1, 2] {
            let writer = Writer::default();
            writer.0.borrow_mut().fail_flush = Some(fail_flush);
            let mut terminal = recording_terminal(writer.clone());
            let error = draw_synchronized(&mut terminal, |frame| {
                frame.render_widget(ratatui::widgets::Paragraph::new("changed"), frame.area());
                frame.set_cursor_position((4, 22));
            })
            .unwrap_err();
            assert_eq!(error.to_string(), "injected flush failure");
            assert!(!terminal.backend().drawing);
            assert!(!terminal.backend().pending_show);
            let bytes = String::from_utf8(writer.0.borrow().bytes.clone()).unwrap();
            assert!(bytes.ends_with("\x1b[?2026l"));
            if fail_flush > 1 {
                assert!(bytes.contains("\x1b[?25l"));
            }
            // Explicit cleanup outside drawing still restores the host cursor.
            terminal.show_cursor().unwrap();
            let bytes = String::from_utf8(writer.0.borrow().bytes.clone()).unwrap();
            assert!(bytes.ends_with("\x1b[?25h"));
        }
    }

    #[test]
    fn synchronized_end_flush_failure_is_reported() {
        let reference = Writer::default();
        let mut terminal = recording_terminal(reference.clone());
        draw_synchronized(&mut terminal, |frame| frame.set_cursor_position((4, 22))).unwrap();
        let last_flush = reference.0.borrow().flushes;

        let writer = Writer::default();
        writer.0.borrow_mut().fail_flush = Some(last_flush);
        let mut terminal = recording_terminal(writer.clone());
        let error = draw_synchronized(&mut terminal, |frame| frame.set_cursor_position((4, 22)))
            .unwrap_err();
        assert_eq!(error.to_string(), "injected flush failure");
        assert!(!terminal.backend().drawing);
        assert!(!terminal.backend().pending_show);
        assert!(
            String::from_utf8(writer.0.borrow().bytes.clone())
                .unwrap()
                .ends_with("\x1b[?2026l")
        );
    }

    #[test]
    fn ratatui_draw_preserves_editing_cursor_and_hides_it_without_an_editor() {
        let backend = CursorBackend::new(TestBackend::new(80, 24));
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.hide_cursor().unwrap();
        terminal.backend_mut().begin_draw();
        terminal
            .draw(|frame| {
                frame.render_widget(
                    ratatui::widgets::Paragraph::new("thinking 123"),
                    frame.area(),
                );
                frame.set_cursor_position((4, 22));
            })
            .unwrap();
        terminal.backend_mut().end_draw();
        assert_eq!(
            terminal.backend().inner.cursor_position(),
            Position::new(4, 22)
        );
        assert!(terminal.backend().inner.cursor_visible());
        terminal.hide_cursor().unwrap();
        terminal.backend_mut().begin_draw();
        terminal.draw(|_| {}).unwrap();
        terminal.backend_mut().end_draw();
        assert!(!terminal.backend().inner.cursor_visible());
    }

    #[test]
    fn redraw_does_not_show_cursor_at_last_updated_cell() {
        let mut backend = CursorBackend::new(TestBackend::new(80, 24));
        backend.hide_cursor().unwrap();
        backend.begin_draw();
        backend.set_cursor_position((18, 5)).unwrap();
        backend.show_cursor().unwrap();
        Backend::flush(&mut backend).unwrap();
        assert!(!backend.inner.cursor_visible());
        backend.set_cursor_position((4, 22)).unwrap();
        assert_eq!(backend.inner.cursor_position(), Position::new(4, 22));
        assert!(backend.inner.cursor_visible());
        backend.end_draw();
    }

    #[test]
    fn hidden_frames_and_abandoned_draws_do_not_leak_pending_show() {
        let mut backend = CursorBackend::new(TestBackend::new(80, 24));
        backend.hide_cursor().unwrap();
        backend.begin_draw();
        backend.show_cursor().unwrap();
        backend.hide_cursor().unwrap();
        backend.set_cursor_position((4, 22)).unwrap();
        assert!(!backend.inner.cursor_visible());
        backend.show_cursor().unwrap();
        backend.end_draw();
        backend.set_cursor_position((0, 0)).unwrap();
        assert!(!backend.inner.cursor_visible());
        // Cleanup outside rendering must still restore the host cursor immediately.
        backend.show_cursor().unwrap();
        assert!(backend.inner.cursor_visible());
    }
}
