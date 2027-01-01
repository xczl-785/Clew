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
};
use tokio::{io::AsyncReadExt, net::windows::named_pipe::NamedPipeServer};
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
        if !matches!(event, Ok(Some(Event::Started))) {
            // The helper closes its diagnostics before publishing a terminal
            // control frame. Diagnostics are never parsed as state or authority.
            let mut diagnostic = Vec::new();
            if (&mut self.diagnostics)
                .take(crate::diagnostics::MAX_DIAGNOSTIC_BYTES as u64)
                .read_to_end(&mut diagnostic)
                .await
                .is_ok()
                && !diagnostic.is_empty()
            {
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
