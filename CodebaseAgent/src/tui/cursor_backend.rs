//! Keep the native cursor hidden until its post-render position is restored.
use std::io::{self, Write};

use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};

pub(super) struct CursorBackend<B> {
    inner: B,
    drawing: bool,
    pending_show: bool,
}

impl<B> CursorBackend<B> {
    pub fn new(inner: B) -> Self {
        Self {
            inner,
            drawing: false,
            pending_show: false,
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
        self.inner.hide_cursor()
    }
    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        if self.drawing {
            // Ratatui 0.30 requests Show before MoveTo. Do not emit Show yet.
            self.pending_show = true;
            Ok(())
        } else {
            self.inner.show_cursor()
        }
    }
    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.inner.get_cursor_position()
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        self.inner.set_cursor_position(position)?;
        if self.pending_show {
            self.inner.show_cursor()?;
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
