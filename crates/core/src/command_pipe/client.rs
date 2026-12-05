//! The `pendevo` command's side of the command pipe (roadmap 22.1): connect to the running
//! app, send a request and read its answer. When no PenDevo runs, [`ClientError::NotRunning`]
//! says so, so the command can open PenDevo in the tray and try again.

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::time::{Duration, Instant};

use crate::command_pipe::protocol::{
    Answer, Failure, LogEntry, PROTOCOL, Progress, Reply, ReplyLine, Request, RequestLine,
};
use crate::platform::windows::open_pipe;

/// Windows' "all pipe instances are busy": the app is between two clients.
const ERROR_PIPE_BUSY: i32 = 231;

/// How long a client waits for a free pipe instance.
const BUSY_WAIT: Duration = Duration::from_secs(5);

/// Why a request got no answer.
#[derive(Debug)]
pub enum ClientError {
    /// No PenDevo serves the pipe.
    NotRunning,
    /// The pipe broke or could not be opened.
    Io(std::io::Error),
    /// The app speaks another protocol version, or sent something unreadable.
    Protocol(String),
    /// The app refused the request; the failure says why and what to do.
    Failure(Failure),
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientError::NotRunning => formatter.write_str("PenDevo is not running."),
            ClientError::Io(error) => write!(formatter, "Cannot talk to PenDevo: {error}."),
            ClientError::Protocol(message) => formatter.write_str(message),
            ClientError::Failure(failure) => formatter.write_str(&failure.message),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<std::io::Error> for ClientError {
    fn from(error: std::io::Error) -> ClientError {
        ClientError::Io(error)
    }
}

/// One connection to the running app.
#[derive(Debug)]
pub struct Connection {
    reader: BufReader<File>,
    writer: File,
}

/// Connects to the current user's running PenDevo.
///
/// Returns the connection, or [`ClientError::NotRunning`] when no PenDevo runs.
pub fn connect() -> Result<Connection, ClientError> {
    connect_to(&super::pipe_name()?)
}

/// Connects to the PenDevo that serves a pipe, so tests never meet a real PenDevo.
///
/// * `name` - the pipe name.
///
/// Returns the connection, or [`ClientError::NotRunning`] when no one serves the pipe.
pub fn connect_to(name: &str) -> Result<Connection, ClientError> {
    let started = Instant::now();
    loop {
        match open_pipe(name) {
            Ok(pipe) => {
                return Ok(Connection {
                    reader: BufReader::new(pipe.try_clone()?),
                    writer: pipe,
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(ClientError::NotRunning);
            }
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY)
                    && started.elapsed() < BUSY_WAIT =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(ClientError::Io(error)),
        }
    }
}

/// Sends one request to the current user's running PenDevo and reads its answer.
///
/// * `request` - the request.
///
/// Returns the answer, or why there is none.
pub fn request(request: &Request) -> Result<Answer, ClientError> {
    connect()?.send(request)
}

impl Connection {
    /// Sends a request and reads its answer. After the answer of a followed log, read the
    /// new lines with [`Connection::next_log_line`].
    ///
    /// * `request` - the request.
    ///
    /// Returns the answer, or why there is none.
    pub fn send(&mut self, request: &Request) -> Result<Answer, ClientError> {
        self.send_with_progress(request, &mut |_| {})
    }

    /// Sends a request and reads its answer, handing each progress line that comes first to
    /// `on_progress` (the downloads of `pendevo create` and `pendevo config`).
    ///
    /// * `request` - the request.
    /// * `on_progress` - called with each progress line.
    ///
    /// Returns the answer, or why there is none.
    pub fn send_with_progress(
        &mut self,
        request: &Request,
        on_progress: &mut dyn FnMut(&Progress),
    ) -> Result<Answer, ClientError> {
        let line = RequestLine {
            protocol: PROTOCOL,
            request: request.clone(),
        };
        let mut text = serde_json::to_string(&line)
            .map_err(|error| ClientError::Protocol(error.to_string()))?;
        text.push('\n');
        self.writer.write_all(text.as_bytes())?;
        loop {
            match self.read_reply()? {
                Some(Reply::Progress(progress)) => on_progress(&progress),
                other => return answer_of(other),
            }
        }
    }

    /// Reads the next line of a followed log.
    ///
    /// Returns the line, or `None` when PenDevo ended the follow (it closes, or the project
    /// was deleted).
    pub fn next_log_line(&mut self) -> Result<Option<LogEntry>, ClientError> {
        match self.read_reply()? {
            Some(Reply::Log(line)) => Ok(Some(line)),
            Some(Reply::Failure(failure)) => Err(ClientError::Failure(failure)),
            Some(Reply::Answer(_) | Reply::Progress(_)) => Err(ClientError::Protocol(
                "PenDevo sent an answer instead of a log line. Run the command again; if it \
                 keeps failing, restart PenDevo."
                    .to_owned(),
            )),
            None => Ok(None),
        }
    }

    /// Reads one reply line and checks its protocol version.
    ///
    /// Returns the reply, or `None` when PenDevo closed the connection.
    fn read_reply(&mut self) -> Result<Option<Reply>, ClientError> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        read_reply_line(&line).map(Some)
    }
}

/// Returns the answer a reply carries, or why it carries none.
///
/// * `reply` - the reply after any progress lines; `None` when PenDevo closed the connection.
fn answer_of(reply: Option<Reply>) -> Result<Answer, ClientError> {
    match reply {
        Some(Reply::Answer(answer)) => Ok(answer),
        Some(Reply::Failure(failure)) => Err(ClientError::Failure(failure)),
        Some(Reply::Log(_) | Reply::Progress(_)) => Err(ClientError::Protocol(
            "PenDevo sent a log line instead of an answer. Run the command again; if it \
                 keeps failing, restart PenDevo."
                .to_owned(),
        )),
        None => Err(ClientError::Protocol(
            "PenDevo closed the connection without an answer. Run the command again; if \
                 it keeps failing, restart PenDevo."
                .to_owned(),
        )),
    }
}

/// Reads a reply line and checks its protocol version.
///
/// * `line` - the line PenDevo sent.
///
/// Returns the reply, or a protocol error that says what to do.
pub(super) fn read_reply_line(line: &str) -> Result<Reply, ClientError> {
    let unreadable = |error: serde_json::Error| {
        ClientError::Protocol(format!(
            "PenDevo sent an answer this command cannot read: {error}."
        ))
    };
    let value: serde_json::Value = serde_json::from_str(line.trim()).map_err(unreadable)?;
    let protocol = value.get("protocol").and_then(serde_json::Value::as_u64);
    if protocol != Some(u64::from(PROTOCOL)) {
        let theirs = match protocol {
            Some(protocol) => format!("protocol {protocol}"),
            None => "an unknown protocol".to_owned(),
        };
        return Err(ClientError::Protocol(format!(
            "The running PenDevo speaks {theirs}, but this pendevo command speaks protocol \
             {PROTOCOL}. Use the pendevo command that came with the running PenDevo, or quit \
             PenDevo and start the new one."
        )));
    }
    let line: ReplyLine = serde_json::from_value(value).map_err(unreadable)?;
    Ok(line.reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_of_another_protocol_says_what_to_do() {
        let error =
            read_reply_line(r#"{"protocol":2,"reply":{"answer":{"type":"list"}}}"#).unwrap_err();
        let text = error.to_string();
        assert!(text.contains("protocol 2"), "{text}");
        assert!(text.contains("came with the running PenDevo"), "{text}");
    }

    #[test]
    fn a_missing_pipe_means_pendevo_is_not_running() {
        let name = format!("\\\\.\\pipe\\PenDevo-test-missing-{}", std::process::id());
        assert!(matches!(connect_to(&name), Err(ClientError::NotRunning)));
        assert_eq!(
            ClientError::NotRunning.to_string(),
            "PenDevo is not running."
        );
    }
}
