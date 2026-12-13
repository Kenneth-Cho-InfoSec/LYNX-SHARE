//! The real child process and its pipe (`ProcessLauncher` / `ExitWatch` in `parent`), over
//! `std::process::Child`.
//!
//! The child's stdin / stdout are the pipe: a message is a little-endian `u32` length followed by the
//! encoded tree ([`crate::message`]), and a reader thread decodes the child's answers. The child is started
//! as `--<worker-id>:stdio` (see [`LaunchSpec::worker`]), which `child::is_worker_command_line` accepts.
//!
//! On Windows the C++ uses a named pipe and `TerminateProcess`; `std::process` covers both platforms here,
//! and the process's exit is watched with `Child::wait` (the C++'s pidfd / kqueue / process wait).

use std::io::{BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::message::Message;
use crate::parent::{ExitWatch, LaunchSpec, Launched, MessageLink, ProcessLauncher};

/// The largest frame accepted from the child (a hostile or corrupt length is refused).
pub const MAX_FRAME: u32 = 64 * 1024 * 1024;

struct Inner {
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
    incoming: Mutex<Option<Receiver<Message>>>,
    pid: u32,
}

/// A child process and both ends of its pipe.
#[derive(Clone)]
pub struct StdioProcess {
    inner: Arc<Inner>,
}

impl StdioProcess {
    /// Starts `spec` with piped stdin / stdout.
    pub fn launch(spec: &LaunchSpec) -> std::io::Result<Self> {
        let mut child = Command::new(&spec.program).args(&spec.args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
        let pid = child.id();
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new().name("lynx-bridge pipe".to_owned()).spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Some(data) = read_frame(&mut reader) {
                match Message::decode(&data) {
                    Some(message) => {
                        if sender.send(message).is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
        })?;
        Ok(Self { inner: Arc::new(Inner { stdin: Mutex::new(stdin), child: Mutex::new(child), incoming: Mutex::new(Some(receiver)), pid }) })
    }

    /// The next message from the child, up to `timeout`.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<Message> {
        let incoming = self.inner.incoming.lock().unwrap_or_else(|e| e.into_inner());
        incoming.as_ref()?.recv_timeout(timeout).ok()
    }
}

impl MessageLink for StdioProcess {
    fn send(&self, data: Vec<u8>) -> bool {
        let mut stdin = self.inner.stdin.lock().unwrap_or_else(|e| e.into_inner());
        stdin
            .write_all(&(data.len() as u32).to_le_bytes())
            .and_then(|_| stdin.write_all(&data))
            .and_then(|_| stdin.flush())
            .is_ok()
    }
}

impl ExitWatch for StdioProcess {
    fn pid(&self) -> u32 {
        self.inner.pid
    }

    fn try_wait(&self) -> std::io::Result<Option<i32>> {
        let mut child = self.inner.child.lock().unwrap_or_else(|e| e.into_inner());
        Ok(child.try_wait()?.map(|status| status.code().unwrap_or(-1)))
    }

    fn wait(&self) -> std::io::Result<i32> {
        let mut child = self.inner.child.lock().unwrap_or_else(|e| e.into_inner());
        Ok(child.wait()?.code().unwrap_or(-1))
    }

    fn kill(&self) -> std::io::Result<()> {
        self.inner.child.lock().unwrap_or_else(|e| e.into_inner()).kill()
    }
}

/// The portable launcher: starts the program and hands back its pipe, its process and its incoming side.
pub struct StdioLauncher;

impl ProcessLauncher for StdioLauncher {
    fn launch(&self, spec: &LaunchSpec) -> std::io::Result<Launched> {
        let process = StdioProcess::launch(spec)?;
        let incoming = process.inner.incoming.lock().unwrap().take();
        Ok(Launched { link: Box::new(process.clone()), exit: Arc::new(process), incoming })
    }
}

fn read_frame(reader: &mut impl Read) -> Option<Vec<u8>> {
    let mut length = [0u8; 4];
    reader.read_exact(&mut length).ok()?;
    let length = u32::from_le_bytes(length);
    if length > MAX_FRAME {
        return None;
    }
    let mut data = vec![0u8; length as usize];
    reader.read_exact(&mut data).ok()?;
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn cat() -> LaunchSpec {
        LaunchSpec { program: "cat".into(), args: Vec::new() }
    }

    #[cfg(unix)]
    #[test]
    fn a_real_child_process_echoes_messages_through_its_pipe() {
        // cat sends back exactly what it reads: the framed message comes back decoded
        let process = StdioProcess::launch(&cat()).unwrap();
        let sent = Message::new("open").with("seq", 5).with("state", "hello");
        assert!(process.send(sent.encode()));
        assert_eq!(process.recv_timeout(Duration::from_secs(5)), Some(sent));
        assert!(process.pid() > 0);
        process.kill().unwrap();
        let _ = process.wait();
    }

    #[cfg(unix)]
    #[test]
    fn the_child_is_watched_to_its_exit() {
        let process = StdioProcess::launch(&cat()).unwrap();
        assert_eq!(process.try_wait().unwrap(), None);
        process.kill().unwrap();
        let status = process.wait().unwrap();
        assert!(status != 0 || process.try_wait().unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn the_launcher_hands_back_the_incoming_side() {
        let launched = StdioLauncher.launch(&cat()).unwrap();
        let sent = Message::new("ping").with("slot", 1);
        assert!(launched.link.send(sent.encode()));
        assert_eq!(launched.incoming.unwrap().recv_timeout(Duration::from_secs(5)).unwrap(), sent);
        launched.exit.kill().unwrap();
        let _ = launched.exit.wait();
    }

    #[test]
    fn a_worker_launch_spec_names_the_sandbox() {
        let spec = LaunchSpec::worker("/x/LYNX-bridge32", "lynx-plugin-host");
        assert_eq!(spec.args, vec!["--lynx-plugin-host:stdio"]);
    }
}
