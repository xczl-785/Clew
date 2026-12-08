//! Diagnostic for the real Windows console transport, without an Agent or model request.
//! Run under a console/ConPTY with an output directory argument; send two bracketed
//! pastes followed by `x`, Enter, Left, mouse press/release, Esc, Ctrl+C, and scroll up.
#[cfg(windows)]
fn main() -> std::io::Result<()> {
    use crossterm::event::*;
    use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
    use std::os::windows::io::AsRawHandle;
    use std::{
        fs, io,
        path::PathBuf,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::System::Console::GetConsoleMode;
    fn mode() -> io::Result<u32> {
        let input = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("CONIN$")?;
        let mut mode = 0;
        if unsafe { GetConsoleMode(input.as_raw_handle(), &mut mode) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(mode)
    }
    let directory = PathBuf::from(std::env::args_os().nth(1).expect("output directory"));
    fs::create_dir_all(&directory)?;
    let before = mode()?;
    enable_raw_mode()?;
    let mut output = fs::OpenOptions::new().write(true).open("CONOUT$")?;
    let result = (|| -> io::Result<_> {
        crossterm::execute!(output, EnableMouseCapture, EnableBracketedPaste)?;
        let enabled = mode()?;
        fs::write(directory.join("ready"), enabled.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut events = Vec::new();
        let mut releases = 0;
        while Instant::now() < deadline && events.len() < 10 {
            if poll(Duration::from_millis(100))? {
                let event = read()?;
                if matches!(event, Event::Key(key) if key.kind == KeyEventKind::Release) {
                    releases += 1;
                    continue;
                }
                if matches!(
                    event,
                    Event::Resize(..) | Event::FocusGained | Event::FocusLost
                ) {
                    continue;
                }
                events.push(format!("{event:?}"));
            }
        }
        Ok((enabled, events, releases))
    })();
    let paste_cleanup = crossterm::execute!(output, DisableBracketedPaste);
    let mouse_cleanup = crossterm::execute!(output, DisableMouseCapture);
    let raw_cleanup = disable_raw_mode();
    let after = mode()?;
    let (enabled, events, releases) = result?;
    let report = serde_json::json!({"before": before, "enabled": enabled, "after": after,
        "paste_cleanup": paste_cleanup.is_ok(), "mouse_cleanup": mouse_cleanup.is_ok(),
        "raw_cleanup": raw_cleanup.is_ok(), "events": events, "release_events": releases});
    fs::write(
        directory.join("report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("This diagnostic requires a Windows console.");
}
