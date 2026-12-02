//! Control facts for the private helper channel, separate from business stdio.
//!
//! New local protocol: a helper exit code never establishes a business result.
//! Process-tree reclamation is owned separately and is not implied by Exited.

use std::io::{self, Read, Write};

pub(crate) const EVENT_BYTES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    InvalidRequest,
    BackendUnavailable,
    UnsupportedPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Rejected(Rejection),
    Started,
    Exited(i32),
    LaunchFailedUnconfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionFact {
    /// No trustworthy terminal event; execution may have begun.
    Unknown {
        started_observed: bool,
    },
    NotStarted(Rejection),
    RootExited(i32),
    LaunchFailedUnconfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtocolError;

/// Fixed-size, versioned frames on a private inherited control handle.
/// No command, environment, stderr text or unbounded allocation is involved.
pub fn write_event(mut writer: impl Write, event: Event) -> io::Result<()> {
    let (tag, value) = match event {
        Event::Started => (1, 0),
        Event::Exited(code) => (2, code),
        Event::LaunchFailedUnconfirmed => (4, 0),
        Event::Rejected(reason) => (
            3,
            match reason {
                Rejection::InvalidRequest => 1,
                Rejection::BackendUnavailable => 2,
                Rejection::UnsupportedPolicy => 3,
            },
        ),
    };
    let mut frame = [0_u8; EVENT_BYTES];
    frame[..4].copy_from_slice(b"MXC1");
    frame[4] = tag;
    frame[8..].copy_from_slice(&i32::to_le_bytes(value));
    writer.write_all(&frame)?;
    writer.flush()
}

/// EOF before a new frame is distinct from a truncated or malformed frame.
/// The caller must poison its Observer on a decoding error.
pub fn read_event(mut reader: impl Read) -> io::Result<Option<Event>> {
    let mut frame = [0_u8; EVENT_BYTES];
    loop {
        match reader.read(&mut frame[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    reader.read_exact(&mut frame[1..])?;
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid helper control frame");
    if &frame[..4] != b"MXC1" || frame[5..8] != [0; 3] {
        return Err(invalid());
    }
    let value = i32::from_le_bytes(frame[8..12].try_into().unwrap());
    let event = match (frame[4], value) {
        (1, 0) => Event::Started,
        (2, code) => Event::Exited(code),
        (3, 1) => Event::Rejected(Rejection::InvalidRequest),
        (3, 2) => Event::Rejected(Rejection::BackendUnavailable),
        (3, 3) => Event::Rejected(Rejection::UnsupportedPolicy),
        (4, 0) => Event::LaunchFailedUnconfirmed,
        _ => return Err(invalid()),
    };
    Ok(Some(event))
}

#[derive(Default)]
pub struct Observer {
    state: State,
    started_observed: bool,
}

#[derive(Default)]
enum State {
    #[default]
    AwaitingStart,
    Running,
    Rejected(Rejection),
    Exited(i32),
    LaunchFailedUnconfirmed,
    Poisoned,
}

impl Observer {
    pub fn invalidate(&mut self) {
        self.state = State::Poisoned;
    }
    pub fn accept(&mut self, event: Event) -> Result<(), ProtocolError> {
        self.state = match (&self.state, event) {
            (State::AwaitingStart, Event::LaunchFailedUnconfirmed) => {
                State::LaunchFailedUnconfirmed
            }
            (State::AwaitingStart, Event::Rejected(reason)) => State::Rejected(reason),
            (State::AwaitingStart, Event::Started) => {
                self.started_observed = true;
                State::Running
            }
            (State::Running, Event::Exited(code)) => State::Exited(code),
            _ => {
                self.state = State::Poisoned;
                return Err(ProtocolError);
            }
        };
        Ok(())
    }

    pub fn finish(self) -> ExecutionFact {
        self.snapshot()
    }

    pub fn snapshot(&self) -> ExecutionFact {
        match self.state {
            State::LaunchFailedUnconfirmed => ExecutionFact::LaunchFailedUnconfirmed,
            State::Rejected(reason) => ExecutionFact::NotStarted(reason),
            State::Exited(code) => ExecutionFact::RootExited(code),
            _ => ExecutionFact::Unknown {
                started_observed: self.started_observed,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_launch_failure_and_live_observations_are_not_rewritten() {
        let mut observer = Observer::default();
        observer.accept(Event::LaunchFailedUnconfirmed).unwrap();
        assert_eq!(observer.snapshot(), ExecutionFact::LaunchFailedUnconfirmed);
        let mut bytes = Vec::new();
        write_event(&mut bytes, Event::LaunchFailedUnconfirmed).unwrap();
        assert_eq!(
            read_event(bytes.as_slice()).unwrap(),
            Some(Event::LaunchFailedUnconfirmed)
        );
        let mut observer = Observer::default();
        observer.accept(Event::Started).unwrap();
        assert_eq!(
            observer.snapshot(),
            ExecutionFact::Unknown {
                started_observed: true
            }
        );
        observer.accept(Event::Exited(1)).unwrap();
        assert_eq!(observer.snapshot(), ExecutionFact::RootExited(1));
    }

    #[test]
    fn frames_preserve_signed_exit_and_never_parse_business_text() {
        for event in [
            Event::Started,
            Event::Exited(i32::MIN),
            Event::Exited(1),
            Event::Rejected(Rejection::BackendUnavailable),
        ] {
            let mut bytes = Vec::new();
            write_event(&mut bytes, event).unwrap();
            assert_eq!(bytes.len(), 12);
            assert_eq!(read_event(bytes.as_slice()).unwrap(), Some(event));
        }
        assert!(read_event(b"hello stderr".as_slice()).is_err());
        assert_eq!(read_event([].as_slice()).unwrap(), None);
        assert_eq!(
            read_event(b"MXC1".as_slice()).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }

    #[test]
    fn unknown_version_reserved_fields_and_payload_are_rejected() {
        let mut bytes = Vec::new();
        write_event(&mut bytes, Event::Started).unwrap();
        for index in [3, 4, 5, 8] {
            let mut bad = bytes.clone();
            bad[index] = 99;
            assert_eq!(
                read_event(bad.as_slice()).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
        let mut observer = Observer::default();
        observer.accept(Event::Started).unwrap();
        observer.accept(Event::Exited(0)).unwrap();
        observer.invalidate();
        assert_eq!(
            observer.finish(),
            ExecutionFact::Unknown {
                started_observed: true
            }
        );
    }

    #[test]
    fn business_exit_one_is_not_launch_failure() {
        let mut observer = Observer::default();
        observer.accept(Event::Started).unwrap();
        observer.accept(Event::Exited(1)).unwrap();
        assert_eq!(observer.finish(), ExecutionFact::RootExited(1));
        let mut rejected = Observer::default();
        rejected
            .accept(Event::Rejected(Rejection::BackendUnavailable))
            .unwrap();
        assert_eq!(
            rejected.finish(),
            ExecutionFact::NotStarted(Rejection::BackendUnavailable)
        );
    }

    #[test]
    fn disconnected_channel_does_not_prove_not_started() {
        assert_eq!(
            Observer::default().finish(),
            ExecutionFact::Unknown {
                started_observed: false
            }
        );
        let mut observer = Observer::default();
        observer.accept(Event::Started).unwrap();
        assert_eq!(
            observer.finish(),
            ExecutionFact::Unknown {
                started_observed: true
            }
        );
    }

    #[test]
    fn invalid_order_poisoned_instead_of_preserving_success() {
        let mut observer = Observer::default();
        assert_eq!(observer.accept(Event::Exited(0)), Err(ProtocolError));
        assert_eq!(observer.accept(Event::Started), Err(ProtocolError));
        assert_eq!(
            observer.finish(),
            ExecutionFact::Unknown {
                started_observed: false
            }
        );
        let mut observer = Observer::default();
        observer.accept(Event::Started).unwrap();
        observer.accept(Event::Exited(0)).unwrap();
        assert_eq!(
            observer.accept(Event::Rejected(Rejection::BackendUnavailable)),
            Err(ProtocolError)
        );
        assert_eq!(
            observer.finish(),
            ExecutionFact::Unknown {
                started_observed: true
            }
        );
    }
}
