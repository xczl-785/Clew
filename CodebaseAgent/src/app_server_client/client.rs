//! Private stdio client. The reader never waits for presentation consumption.
use std::{
    collections::BTreeMap,
    io,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::Value;
use tokio::{
    io::{AsyncWriteExt, BufReader},
    process::{Child, Command as ProcessCommand},
    sync::{mpsc, oneshot},
    task::{JoinError, JoinHandle},
    time::timeout,
};

use super::wire::{Command, Frame, Request, read_frame, write_frame};

const CLOSE_GRACE: Duration = Duration::from_secs(6);
const KILL_GRACE: Duration = Duration::from_millis(750);
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);

type Reply = Result<Value, String>;

#[derive(Default)]
struct Pending {
    last_id: u64,
    closed: Option<String>,
    replies: BTreeMap<u64, oneshot::Sender<Reply>>,
}

impl Pending {
    fn close(&mut self, reason: String) {
        if self.closed.is_some() {
            return;
        }
        self.closed = Some(reason.clone());
        for (_, pending) in std::mem::take(&mut self.replies) {
            let _ = pending.send(Err(reason.clone()));
        }
    }
}

/// Request admission is bounded independently of the local event consumer.
#[derive(Clone)]
pub struct ClientHandle {
    pending: Arc<Mutex<Pending>>,
    capacity: usize,
    writer: mpsc::Sender<Request>,
}

impl ClientHandle {
    pub async fn request(&self, command: Command) -> Reply {
        let (send, recv) = oneshot::channel();
        {
            let mut state = self.pending.lock().unwrap();
            if let Some(closed) = &state.closed {
                return Err(closed.clone());
            }
            if state.replies.len() >= self.capacity {
                return Err("app server client is busy".into());
            }
            let id = state
                .last_id
                .checked_add(1)
                .ok_or("app server request ID exhausted")?;
            state.last_id = id;
            state.replies.insert(id, send);
            // Serialize admission and writer enqueue, but never hold the lock
            // across a wait. A dropped caller retains its slot until the reply,
            // so that its eventual response is still recognized.
            match self.writer.try_send(Request { id, command }) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(_)) => {
                    state.replies.remove(&id);
                    return Err("app server client is busy".into());
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    state.close("app server writer is closed".into());
                    return Err("app server writer is closed".into());
                }
            }
        }
        recv.await
            .unwrap_or_else(|_| Err("app server response channel closed".into()))
    }
}

pub struct Client {
    handle: ClientHandle,
    events: mpsc::UnboundedReceiver<Frame>,
    stop: Option<oneshot::Sender<()>>,
    driver: Option<JoinHandle<io::Result<()>>>,
}

impl Client {
    pub fn spawn(mut command: ProcessCommand, capacity: usize) -> io::Result<Self> {
        if capacity == 0 || capacity > tokio::sync::Semaphore::MAX_PERMITS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid app server client capacity",
            ));
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn()?;
        let mut input = child.stdin.take().ok_or_else(|| missing_pipe("stdin"))?;
        let mut output = BufReader::new(child.stdout.take().ok_or_else(|| missing_pipe("stdout"))?);
        let (writer, mut commands) = mpsc::channel::<Request>(capacity);
        let (publish, events) = mpsc::unbounded_channel();
        let (stop, stopped) = oneshot::channel();
        let pending = Arc::new(Mutex::new(Pending::default()));
        let route = Arc::clone(&pending);
        let mut reader = tokio::spawn(async move {
            loop {
                let frame: Option<Frame> = read_frame(&mut output).await?;
                match frame {
                    Some(Frame::Response { id, result }) => {
                        let pending = route.lock().unwrap().replies.remove(&id);
                        let pending = pending.ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "unmatched app server response",
                            )
                        })?;
                        let _ = pending.send(result);
                    }
                    Some(event) => publish.send(event).map_err(|_| {
                        io::Error::new(
                            io::ErrorKind::BrokenPipe,
                            "app server event receiver closed",
                        )
                    })?,
                    None => {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "app server stdout closed",
                        ));
                    }
                }
            }
        });
        let mut write_loop = tokio::spawn(async move {
            while let Some(message) = commands.recv().await {
                timeout(WRITE_TIMEOUT, async {
                    write_frame(&mut input, &message).await?;
                    input.flush().await
                })
                .await
                .map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::TimedOut,
                        "app server request write timed out",
                    )
                })??;
            }
            Ok::<(), io::Error>(())
        });
        let driver_pending = Arc::clone(&pending);
        let driver = tokio::spawn(async move {
            let reason = tokio::select! {
                _ = stopped => "app server client closed".to_owned(),
                res = &mut reader => task_end("reader", res),
                res = &mut write_loop => task_end("writer", res),
            };
            driver_pending.lock().unwrap().close(reason);
            reader.abort();
            write_loop.abort();
            reap_child(&mut child).await
        });
        Ok(Self {
            handle: ClientHandle {
                pending,
                capacity,
                writer,
            },
            events,
            stop: Some(stop),
            driver: Some(driver),
        })
    }

    pub fn handle(&self) -> ClientHandle {
        self.handle.clone()
    }

    pub async fn request(&self, command: Command) -> Reply {
        self.handle.request(command).await
    }

    pub async fn next_event(&mut self) -> Option<Frame> {
        self.events.recv().await
    }

    pub async fn close(mut self) -> io::Result<()> {
        self.signal_stop();
        match self.driver.take() {
            Some(driver) => driver.await.map_err(io::Error::other)?,
            None => Ok(()),
        }
    }

    fn signal_stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            self.handle
                .pending
                .lock()
                .unwrap()
                .close("app server client closed".into());
            let _ = stop.send(());
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // Leave the driver running only through its bounded shutdown. The
        // driver owns the process and kill_on_drop remains the final guard.
        self.signal_stop();
    }
}

fn missing_pipe(pipe: &str) -> io::Error {
    io::Error::other(format!("missing app server {pipe} pipe"))
}

fn task_end(task: &str, result: Result<io::Result<()>, JoinError>) -> String {
    match result {
        Ok(Ok(())) => format!("app server {task} closed"),
        Ok(Err(error)) => format!("app server {task}: {error}"),
        Err(_) => format!("app server {task} task stopped"),
    }
}

async fn reap_child(child: &mut Child) -> io::Result<()> {
    match timeout(CLOSE_GRACE, child.wait()).await {
        Ok(result) => return result.map(|_| ()),
        Err(_) => child.start_kill()?,
    }
    timeout(KILL_GRACE, child.wait())
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "app server child did not exit"))??;
    Ok(())
}
