//! Opt-in probes: record current behavior without prescribing its replacement.
use super::*;
use ratatui::backend::{Backend, ClearType, TestBackend, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};

#[tokio::test]
#[ignore = "diagnostic evidence for completed empty activity spacing"]
async fn diagnostic_completed_empty_group_spacing() {
    struct Answer;
    impl Model for Answer {
        async fn sample(
            &mut self,
            _: codebase_agent::ModelRequest,
        ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
            Ok(codebase_agent::ModelResponse::final_text("answer"))
        }
    }
    let mut real = TuiState::new(tests::metadata());
    real.begin_turn("question".into());
    let group = real.active_group.unwrap();
    let mut agent = Agent::new(
        Answer,
        codebase_agent::AgentLimits::new(1, 1_000_000).unwrap(),
        codebase_agent::SessionIdentity::new("thread", "session").unwrap(),
    );
    real.finish_turn(agent.run_turn("question").await);
    assert!(real.conversation.group(group).unwrap().nodes.is_empty());
    let mut direct = TuiState::new(tests::metadata());
    direct.conversation.push_message(
        MessagePresentation::User,
        "You",
        "question",
        DeliveryState::Delivered,
    );
    direct.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "answer",
        DeliveryState::Delivered,
    );
    for (name, state) in [
        ("begin_finish", &mut real),
        ("direct_messages", &mut direct),
    ] {
        state.observation_mode = ObservationMode::Hidden;
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| draw(frame, state)).unwrap();
        println!(
            "{name}: total_rows={}",
            state.conversation_layout.lines.len()
        );
        for (row, line) in state.conversation_layout.lines.iter().enumerate() {
            println!(
                "row={row} text={:?} entry={} part={} field={} byte={}",
                line.text,
                line.position.entry,
                line.position.part,
                line.position.field,
                line.position.byte
            );
        }
        for message in &state.conversation_layout.messages {
            println!("entry={} own_rows={}", message.id, message.lines.len());
        }
    }
}

struct CountingBackend {
    inner: TestBackend,
    hides: usize,
    shows: usize,
    moves: usize,
    changed_cells: usize,
}
impl Backend for &mut CountingBackend {
    type Error = std::convert::Infallible;
    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        let content = content.collect::<Vec<_>>();
        self.changed_cells += content.len();
        self.inner.draw(content.into_iter())
    }
    fn append_lines(&mut self, n: u16) -> Result<(), Self::Error> {
        self.inner.append_lines(n)
    }
    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.hides += 1;
        self.inner.hide_cursor()
    }
    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.shows += 1;
        self.inner.show_cursor()
    }
    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.inner.get_cursor_position()
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, p: P) -> Result<(), Self::Error> {
        self.moves += 1;
        self.inner.set_cursor_position(p)
    }
    fn clear(&mut self) -> Result<(), Self::Error> {
        self.inner.clear()
    }
    fn clear_region(&mut self, t: ClearType) -> Result<(), Self::Error> {
        self.inner.clear_region(t)
    }
    fn size(&self) -> Result<Size, Self::Error> {
        self.inner.size()
    }
    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.inner.window_size()
    }
    fn flush(&mut self) -> Result<(), Self::Error> {
        Backend::flush(&mut self.inner)
    }
}

#[test]
#[ignore = "diagnostic evidence for repeated cursor visibility commands"]
fn diagnostic_repeated_draw_cursor_commands() {
    // Test the public wrapper via a backend reference, retained after Terminal drops.
    let mut backend = CountingBackend {
        inner: TestBackend::new(80, 24),
        hides: 0,
        shows: 0,
        moves: 0,
        changed_cells: 0,
    };
    {
        let mut terminal = Terminal::new(CursorBackend::new(&mut backend)).unwrap();
        for _ in 0..20 {
            terminal.hide_cursor().unwrap();
            terminal.backend_mut().begin_draw();
            terminal
                .draw(|frame| frame.set_cursor_position((4, 22)))
                .unwrap();
            terminal.backend_mut().end_draw();
        }
    }
    println!(
        "frames=20 hides={} shows={} moves={} changed_cells={}",
        backend.hides, backend.shows, backend.moves, backend.changed_cells
    );
}
