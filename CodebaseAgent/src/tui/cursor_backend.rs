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
}

impl<B> CursorBackend<B> {
    pub fn new(inner: B) -> Self {
        Self {
            inner,
            drawing: false,
            pending_show: false,
            visible: None,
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
}

impl<B: Backend> Backend for CursorBackend<B> {
    type Error = B::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.inner.draw(content)
    }
    fn append_lines(&mut self, n: u16) -> Result<(), Self::Error> {
        self.inner.append_lines(n)
    }
    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.pending_show = false;
        if self.visible != Some(false) {
            self.inner.hide_cursor()?;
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
            self.inner.show_cursor()?;
            self.visible = Some(true);
            Ok(())
        }
    }
    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.inner.get_cursor_position()
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        self.inner.set_cursor_position(position)?;
        if self.pending_show {
            if self.visible != Some(true) {
                self.inner.show_cursor()?;
                self.visible = Some(true);
            }
            self.pending_show = false;
        }
        Ok(())
    }
    fn clear(&mut self) -> Result<(), Self::Error> {
        self.inner.clear()
    }
    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), Self::Error> {
        self.inner.clear_region(clear_type)
    }
    fn size(&self) -> Result<Size, Self::Error> {
        self.inner.size()
    }
    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.inner.window_size()
    }
    fn flush(&mut self) -> Result<(), Self::Error> {
        self.inner.flush()
    }
}

/// Freeze presentation until both cell differences and the final cursor position
/// are ready. This avoids visibility toggles on every animation/streaming frame.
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
    if let Err(error) = execute!(terminal.backend_mut(), BeginSynchronizedUpdate) {
        // A write/flush can fail after part of Begin reached the terminal.
        let _ = execute!(terminal.backend_mut(), EndSynchronizedUpdate);
        return Err(error);
    }
    terminal.backend_mut().begin_draw();
    let result = terminal.draw(render).map(|_| ());
    if result.is_err() {
        // A failed diff or MoveTo must not expose an unconfirmed cursor position.
        let _ = terminal.hide_cursor();
    }
    terminal.backend_mut().end_draw();
    let end = execute!(terminal.backend_mut(), EndSynchronizedUpdate);
    result.and(end)
}

// Terminal setup/style/cleanup commands retain their ordinary Write behavior.
impl<B: Write> Write for CursorBackend<B> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.inner.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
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
    fn changing_frames_are_synchronized_without_repeated_visibility_commands() {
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
        assert_eq!(bytes.matches("\x1b[?25h").count(), 1);
        assert_eq!(bytes.matches("\x1b[?25l").count(), 0);
        assert_eq!(bytes.matches("\x1b[?2026h").count(), 20);
        assert_eq!(bytes.matches("\x1b[?2026l").count(), 20);
        for transaction in bytes.split("\x1b[?2026h").skip(1) {
            let end = transaction.find("\x1b[?2026l").unwrap();
            let position = transaction.rfind("\x1b[23;5H").unwrap();
            assert!(position < end);
            if let Some(show) = transaction.find("\x1b[?25h") {
                assert!(position < show && show < end);
            }
        }
        for _ in 0..2 {
            draw_synchronized(&mut terminal, |_| {}).unwrap();
        }
        draw_synchronized(&mut terminal, |frame| frame.set_cursor_position((8, 22))).unwrap();
        let bytes = String::from_utf8(writer.0.borrow().bytes.clone()).unwrap();
        assert_eq!(bytes.matches("\x1b[?25l").count(), 1);
        assert_eq!(bytes.matches("\x1b[?25h").count(), 2);
        assert!(bytes.rfind("\x1b[23;9H").unwrap() < bytes.rfind("\x1b[?25h").unwrap());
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
