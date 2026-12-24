//! One running app per flavor. The first process listens on a local socket
//! (a named pipe on Windows, an abstract or file socket on Unix); a second
//! launch sends its arguments there and exits, and the first one brings its
//! window forward.

use std::io::{self, BufRead as _, BufReader, Write as _};
use std::sync::mpsc;
use std::thread;

use interprocess::local_socket::{
    GenericFilePath, GenericNamespaced, ListenerOptions, Name, Stream, prelude::*,
};

use crate::Flavor;

/// A request from a second launch: its command-line arguments (without the
/// program path).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activation {
    pub args: Vec<String>,
}

/// Held by the first instance. Dropping it stops listening.
pub struct Instance {
    activations: mpsc::Receiver<Activation>,
}

impl Instance {
    /// Activation requests since the last call.
    pub fn poll(&self) -> Vec<Activation> {
        self.activations.try_iter().collect()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SingleInstanceError {
    /// Another instance is running and was asked to come forward: exit now.
    #[error("another instance is already running")]
    AlreadyRunning,
    #[error("single instance: {0}")]
    Io(#[from] io::Error),
}

fn socket_name(id: &str) -> io::Result<Name<'static>> {
    if GenericNamespaced::is_supported() {
        format!("{id}.instance").to_ns_name::<GenericNamespaced>()
    } else {
        let path = std::env::temp_dir().join(format!("{id}.instance.sock"));
        path.to_fs_name::<GenericFilePath>()
            .map(|name| name.into_owned())
    }
}

/// Becomes the running instance, or forwards `args` to the one already
/// running and returns [`SingleInstanceError::AlreadyRunning`].
///
/// A `profile` (a second account, for testing) is an instance of its own.
pub fn acquire(
    flavor: Flavor,
    profile: Option<&str>,
    args: Vec<String>,
) -> Result<Instance, SingleInstanceError> {
    let id = flavor.identifier();
    match profile {
        Some(profile) => acquire_with_id(&format!("{id}.{profile}"), args),
        None => acquire_with_id(id, args),
    }
}

pub(crate) fn acquire_with_id(
    id: &str,
    args: Vec<String>,
) -> Result<Instance, SingleInstanceError> {
    if signal_existing(id, &args).is_ok() {
        return Err(SingleInstanceError::AlreadyRunning);
    }
    let listener = match ListenerOptions::new()
        .name(socket_name(id)?)
        // A file socket left by a crashed instance is replaced.
        .try_overwrite(true)
        .create_sync()
    {
        Ok(listener) => listener,
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            // Lost a race with another instance starting at the same moment.
            return match signal_existing(id, &args) {
                Ok(()) => Err(SingleInstanceError::AlreadyRunning),
                Err(_) => Err(SingleInstanceError::Io(error)),
            };
        }
        Err(error) => return Err(error.into()),
    };

    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("deni-single-instance".into())
        .spawn(move || {
            for connection in listener.incoming().filter_map(Result::ok) {
                let mut reader = BufReader::new(connection);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let args: Vec<String> = serde_json::from_str(line.trim()).unwrap_or_default();
                let _ = reader.get_mut().write_all(b"ok\n");
                if tx.send(Activation { args }).is_err() {
                    break;
                }
            }
        })?;
    Ok(Instance { activations: rx })
}

/// Sends `args` to a running instance and waits for its acknowledgement.
fn signal_existing(id: &str, args: &[String]) -> io::Result<()> {
    let stream = Stream::connect(socket_name(id)?)?;
    let mut reader = BufReader::new(stream);
    let mut message = serde_json::to_string(args).map_err(io::Error::other)?;
    message.push('\n');
    reader.get_mut().write_all(message.as_bytes())?;
    let mut ack = String::new();
    reader.read_line(&mut ack)?;
    if ack.trim() == "ok" {
        Ok(())
    } else {
        Err(io::Error::other("no acknowledgement"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn second_launch_is_forwarded_to_the_first() {
        let id = format!("app.deniai.desktop.test.{}", std::process::id());
        let first = acquire_with_id(&id, vec![]).expect("first instance");
        let second = acquire_with_id(&id, vec!["--autostart".into(), "x y".into()]);
        assert!(matches!(second, Err(SingleInstanceError::AlreadyRunning)));

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut received = Vec::new();
        while received.is_empty() && Instant::now() < deadline {
            received = first.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            received,
            vec![Activation {
                args: vec!["--autostart".into(), "x y".into()]
            }]
        );
    }
}
