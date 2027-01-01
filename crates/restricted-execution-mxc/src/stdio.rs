//! Restricted protocol streams owned alongside the original MXC Job.

use crate::{
    execution::{MAX_REQUEST_BYTES, StartError},
    job::ExecutionJob,
    launcher,
    protocol::{self, Event, Rejection},
    request::ExecutionRequest,
};
use std::{
    io::{self, Write},
    os::windows::io::{AsRawHandle, OwnedHandle},
    path::Path,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    net::windows::named_pipe::NamedPipeServer,
};
use windows_sys::Win32::{
    Foundation::{WAIT_FAILED, WAIT_OBJECT_0},
    System::Threading::WaitForSingleObject,
};

pub struct ProtocolPipes {
    pub stdin: NamedPipeServer,
    pub stdout: NamedPipeServer,
    pub stderr: NamedPipeServer,
}

pub struct StdioExecution {
    job: ExecutionJob,
    helper: OwnedHandle,
    control: NamedPipeServer,
    diagnostics: NamedPipeServer,
    terminating: bool,
}

impl StdioExecution {
    pub fn start_restricted(
        helper: &Path,
        request: &ExecutionRequest,
    ) -> Result<(Self, ProtocolPipes), StartError> {
        request.validate().map_err(|_| StartError::InvalidRequest)?;
        if !Path::new(&request.argv[0]).is_absolute() {
            return Err(StartError::InvalidRequest);
        }
        let bytes = serde_json::to_vec(request).map_err(|_| StartError::InvalidRequest)?;
        if bytes.len() > MAX_REQUEST_BYTES {
            return Err(StartError::InvalidRequest);
        }
        if !helper.is_file() {
            return Err(StartError::HelperUnavailable);
        }
        let (helper, stdin) = launcher::spawn_stdio(helper).map_err(|error| match error {
            launcher::SpawnError::NotCreated(_) => StartError::NotStarted,
            launcher::SpawnError::Unconfirmed(_) => StartError::Unconfirmed,
        })?;
        let launcher::Helper {
            job,
            process,
            mut input,
            stdout,
            stderr,
            control,
            diagnostics,
        } = helper;
        // A successful blocking write delivers the whole bounded startup
        // request before the pipe is dropped to signal EOF. This worker does
        // not own the Job and unblocks when the helper exits.
        std::thread::Builder::new()
            .spawn(move || {
                let _ = input.write_all(&bytes);
            })
            .map_err(|_| StartError::Unconfirmed)?;
        Ok((
            Self {
                job,
                helper: process,
                control,
                diagnostics,
                terminating: false,
            },
            ProtocolPipes {
                stdin,
                stdout,
                stderr,
            },
        ))
    }

    /// The private helper channel is the authority for native launch admission.
    /// Call once before beginning protocol exchanges.
    pub async fn ready(&mut self) -> Result<(), StartError> {
        let mut bytes = [0; protocol::EVENT_BYTES];
        self.control
            .read_exact(&mut bytes)
            .await
            .map_err(|_| StartError::Unconfirmed)?;
        let event = protocol::read_event(bytes.as_slice());
        if matches!(
            event,
            Ok(Some(Event::Rejected(_) | Event::LaunchFailedUnconfirmed))
        ) {
            // Inspect diagnostics only for a valid terminal admission frame.
            // Even a helper that keeps this pipe open cannot delay the already
            // authoritative result beyond the short best-effort deadline.
            if let Some(diagnostic) = read_diagnostic(&mut self.diagnostics).await {
                eprintln!("{}", String::from_utf8_lossy(&diagnostic));
            }
        }
        match event {
            Ok(Some(Event::Started)) => Ok(()),
            Ok(Some(Event::Rejected(Rejection::BackendUnavailable))) => {
                Err(StartError::HelperUnavailable)
            }
            Ok(Some(Event::Rejected(_))) => Err(StartError::InvalidRequest),
            _ => Err(StartError::Unconfirmed),
        }
    }

    /// The owner drops its business pipes first. Job termination is the native
    /// Windows stop operation and preserves the same ownership for polling.
    pub fn signal_stop(&mut self, _force: bool) -> io::Result<()> {
        if !self.terminating {
            if let Err(error) = self.job.terminate(u32::MAX)
                && self.job.active_processes()? != 0
            {
                return Err(error);
            }
            self.terminating = true;
        }
        Ok(())
    }

    pub fn try_reclaim(&mut self) -> io::Result<bool> {
        if self.job.active_processes()? == 0 {
            return Ok(true);
        }
        if !self.terminating {
            // SAFETY: This handle refers to the original owned helper, never
            // to a numerical PID. A zero timeout cannot block the actor.
            let result = unsafe { WaitForSingleObject(self.helper.as_raw_handle(), 0) };
            match result {
                WAIT_OBJECT_0 => self.signal_stop(true)?,
                WAIT_FAILED => return Err(io::Error::last_os_error()),
                _ => {}
            }
        }
        Ok(false)
    }
}

async fn read_diagnostic(reader: impl AsyncRead + Unpin) -> Option<Vec<u8>> {
    let mut diagnostic = Vec::new();
    let mut bounded = reader.take(crate::diagnostics::MAX_DIAGNOSTIC_BYTES as u64);
    let read = bounded.read_to_end(&mut diagnostic);
    if tokio::time::timeout(Duration::from_millis(100), read)
        .await
        .is_ok_and(|outcome| outcome.is_ok())
        && !diagnostic.is_empty()
    {
        Some(diagnostic)
    } else {
        None
    }
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[test]
    fn retained_diagnostic_writer_cannot_block_admission_indefinitely() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let (mut writer, reader) = tokio::io::duplex(64);
            writer.write_all(b"partial diagnostic").await.unwrap();
            // Writer intentionally stays open across the read deadline.
            assert!(
                tokio::time::timeout(Duration::from_secs(1), read_diagnostic(reader))
                    .await
                    .unwrap()
                    .is_none()
            );
            drop(writer);
            let (mut writer, reader) = tokio::io::duplex(64);
            writer.write_all(b"complete diagnostic").await.unwrap();
            drop(writer);
            assert_eq!(
                read_diagnostic(reader).await.unwrap(),
                b"complete diagnostic"
            );
        });
    }
}
