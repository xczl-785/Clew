//! Terminal title ownership lasts for the host, not for one model or conversation.
use std::io;
#[cfg(not(windows))]
use std::io::Write;

pub(super) fn project_name(root: &str) -> &str {
    root.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(root)
}

fn safe_part(text: &str, width: u16) -> String {
    let clean: String = text.chars().filter(|ch| !ch.is_control()).collect();
    super::truncate_columns(clean.trim(), width)
}

pub(super) fn title(root: &str, name: Option<&str>) -> String {
    let project = safe_part(project_name(root), 32);
    let name = name
        .map(|name| safe_part(name, 48))
        .filter(|name| !name.is_empty());
    format!("{project} · {}", name.as_deref().unwrap_or("CodebaseAgent"))
}

pub(super) struct WindowTitle {
    last: Option<String>,
    #[cfg(windows)]
    original: Vec<u16>,
}

impl WindowTitle {
    pub(super) fn new() -> Self {
        #[cfg(windows)]
        let original = {
            let mut buffer = vec![0u16; 32768];
            // The buffer is writable and its length is supplied to the console API.
            let count = unsafe {
                windows_sys::Win32::System::Console::GetConsoleTitleW(
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                )
            };
            buffer.truncate(count as usize);
            buffer.push(0);
            buffer
        };
        #[cfg(not(windows))]
        {
            // Save the window title on terminals implementing the xterm title stack.
            let mut out = io::stdout();
            let _ = out.write_all(b"\x1b[22;0t");
            let _ = out.flush();
        }
        Self {
            last: None,
            #[cfg(windows)]
            original,
        }
    }

    pub(super) fn update(&mut self, root: &str, name: Option<&str>) {
        let next = title(root, name);
        if self.last.as_ref() == Some(&next) {
            return;
        }
        if crossterm::execute!(io::stdout(), crossterm::terminal::SetTitle(&next)).is_ok() {
            self.last = Some(next);
        }
    }
}

impl Drop for WindowTitle {
    fn drop(&mut self) {
        #[cfg(windows)]
        // The saved title is a null-terminated UTF-16 string owned by this guard.
        unsafe {
            windows_sys::Win32::System::Console::SetConsoleTitleW(self.original.as_ptr());
        }
        #[cfg(not(windows))]
        {
            let mut out = io::stdout();
            let _ = out.write_all(b"\x1b[23;0t");
            let _ = out.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles_use_project_and_optional_name_without_terminal_controls() {
        assert_eq!(
            title("D:/Program/CGraph-main/", None),
            "CGraph-main · CodebaseAgent"
        );
        assert_eq!(
            title("D:\\Program\\CGraph-main", Some("快捷键清理")),
            "CGraph-main · 快捷键清理"
        );
        assert_eq!(title("repo", Some(" \n\t")), "repo · CodebaseAgent");
        let value = title("repo", Some("task\x1b]2;bad\x07"));
        assert!(!value.chars().any(char::is_control));
        assert!(title("repo", Some(&"长".repeat(100))).chars().count() < 60);
    }
}
