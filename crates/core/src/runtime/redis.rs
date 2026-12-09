//! Starting a Redis instance (roadmap 36.11). Redis opens its port at once but answers
//! `-LOADING` while it reads a big `dump.rdb` or append-only file into memory, which can take
//! minutes. A start therefore waits until `PING` gets a real answer, as long as the process is
//! alive and up to [`DATABASE_START_LIMIT`], like the database servers of roadmap 36.10.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use crate::databases::instance::Instance;
use crate::paths::Paths;
use crate::ports::Port;
use crate::power::Clock;
use crate::process::state::StateKind;
use crate::process::supervisor::{Service, ServiceStatus};
use crate::runtime::RunError;
use crate::runtime::shared::{redis_label, redis_log, redis_password};
#[cfg(doc)]
use crate::runtime::slow_start::DATABASE_START_LIMIT;
use crate::runtime::slow_start::{StartControl, finish_start, start_limit_passed};

/// How long one `PING` may take to connect and to be answered.
const PING_TIMEOUT: Duration = Duration::from_secs(2);
/// Pause between two `PING`s while Redis loads its data.
const PING_PAUSE: Duration = Duration::from_millis(250);

/// Starts (or restarts) a Redis instance's service and waits until Redis has loaded its data.
///
/// * `paths` - the app folders.
/// * `instance` - the Redis instance.
/// * `service` - its service, made from `redis_spec`.
/// * `control` - lets Stop reach the start from another thread.
/// * `clock` - the service's clock, for the start limit.
/// * `restart` - restart a running service instead of starting a stopped one.
///
/// Returns the status once Redis answers, [`RunError::StoppedDuringStart`] when Stop was
/// pressed meanwhile, or why it did not start (also "took longer than 20 minutes").
pub fn start_redis(
    paths: &Paths,
    instance: &Instance,
    service: &Arc<Service>,
    control: &StartControl,
    clock: &dyn Clock,
    restart: bool,
) -> Result<ServiceStatus, RunError> {
    let label = redis_label(paths, instance);
    if !control.begin(service) {
        return Err(RunError::StoppedDuringStart { service: label });
    }
    let password = redis_password(instance).ok().flatten();
    let since = clock.now();
    let result = if restart {
        service.restart()
    } else {
        service.start()
    };
    let mut ready = false;
    if let Ok(status) = &result
        && status.state.kind() == StateKind::Running
    {
        let alive = || service.status().state.kind() == StateKind::Running && !control.stop_asked();
        ready = wait_until_loaded(instance.port, password.as_deref(), &alive, clock, since);
    }
    if control.stop_asked() {
        // Stop came before the service had begun, so its own stop found nothing to stop.
        if matches!(
            service.status().state.kind(),
            StateKind::Starting | StateKind::Running
        ) {
            let _ = service.stop();
        }
        return Err(RunError::StoppedDuringStart { service: label });
    }
    result?;
    finish_start(service, ready, label, redis_log(paths, instance))
}

/// Waits until Redis answers `PING` with anything but `-LOADING`.
///
/// * `port` - the instance port.
/// * `password` - sent with `AUTH` first when the instance has one.
/// * `alive` - whether to keep waiting: the process runs and Stop was not pressed.
/// * `clock` - the server's clock.
/// * `since` - when the start began on that clock; the wait ends at the start limit.
///
/// Returns `true` once Redis has loaded its data.
pub fn wait_until_loaded(
    port: Port,
    password: Option<&str>,
    alive: &dyn Fn() -> bool,
    clock: &dyn Clock,
    since: Duration,
) -> bool {
    loop {
        if let Some(reply) = ping(port, password)
            && is_loaded(&reply)
        {
            return true;
        }
        if !alive() || start_limit_passed(clock, since) {
            return false;
        }
        std::thread::sleep(PING_PAUSE);
    }
}

/// Returns whether a reply to `PING` comes from a Redis that has loaded its data. Any reply
/// but `-LOADING` counts: an error such as `-NOAUTH` still comes from a server that serves.
///
/// * `reply` - the last reply line, such as `+PONG`.
pub fn is_loaded(reply: &str) -> bool {
    !reply.starts_with("-LOADING")
}

/// Sends `PING` (after `AUTH` when there is a password) and returns the reply to `PING`.
///
/// * `port` - the instance port.
/// * `password` - the instance password, or `None`.
///
/// Returns the reply line without its line break, or `None` when Redis did not answer.
fn ping(port: Port, password: Option<&str>) -> Option<String> {
    let address = SocketAddr::from(([127, 0, 0, 1], port.0));
    let mut stream = TcpStream::connect_timeout(&address, PING_TIMEOUT).ok()?;
    stream.set_read_timeout(Some(PING_TIMEOUT)).ok()?;
    let mut request = Vec::new();
    let mut replies = 1;
    if let Some(password) = password.filter(|password| !password.is_empty()) {
        request.extend_from_slice(&command(&["AUTH", password]));
        replies += 1;
    }
    request.extend_from_slice(&command(&["PING"]));
    stream.write_all(&request).ok()?;
    let mut received = Vec::new();
    let mut buffer = [0u8; 512];
    while received.windows(2).filter(|pair| pair == b"\r\n").count() < replies {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return None;
        }
        received.extend_from_slice(&buffer[..read]);
    }
    let text = String::from_utf8_lossy(&received).into_owned();
    text.split("\r\n").nth(replies - 1).map(str::to_owned)
}

/// Writes a Redis command in the protocol's array form, so a password with spaces or quotes
/// reaches Redis as it is.
///
/// * `parts` - the command and its arguments.
fn command(parts: &[&str]) -> Vec<u8> {
    let mut bytes = format!("*{}\r\n", parts.len()).into_bytes();
    for part in parts {
        bytes.extend_from_slice(format!("${}\r\n", part.len()).as_bytes());
        bytes.extend_from_slice(part.as_bytes());
        bytes.extend_from_slice(b"\r\n");
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A clock that moves only when the test moves it.
    struct TestClock(AtomicU64);

    impl Clock for TestClock {
        fn now(&self) -> Duration {
            Duration::from_secs(self.0.load(Ordering::SeqCst))
        }
        fn resume_count(&self) -> u64 {
            0
        }
    }

    /// Runs a fake Redis that answers each `PING` with the next reply of `replies` (the last
    /// one again once they run out), after `+OK` for an `AUTH`.
    fn fake_redis(replies: Vec<&'static str>) -> Port {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = Port(listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for (answered, stream) in listener.incoming().enumerate() {
                let Ok(mut stream) = stream else {
                    return;
                };
                let mut buffer = [0u8; 512];
                let mut received = Vec::new();
                while !received.ends_with(b"PING\r\n") {
                    let Ok(read) = stream.read(&mut buffer) else {
                        break;
                    };
                    if read == 0 {
                        break;
                    }
                    received.extend_from_slice(&buffer[..read]);
                }
                let mut answer = String::new();
                if String::from_utf8_lossy(&received).contains("AUTH") {
                    answer.push_str("+OK\r\n");
                }
                let reply = replies[answered.min(replies.len() - 1)];
                answer.push_str(reply);
                answer.push_str("\r\n");
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        port
    }

    #[test]
    fn only_loading_means_not_ready() {
        assert!(!is_loaded(
            "-LOADING Redis is loading the dataset in memory"
        ));
        assert!(is_loaded("+PONG"));
        assert!(is_loaded("-NOAUTH Authentication required."));
    }

    #[test]
    fn commands_use_the_array_form() {
        assert_eq!(
            command(&["AUTH", "a b\"c"]),
            b"*2\r\n$4\r\nAUTH\r\n$5\r\na b\"c\r\n".to_vec()
        );
    }

    #[test]
    fn the_wait_lasts_while_redis_loads() {
        let port = fake_redis(vec![
            "-LOADING Redis is loading the dataset in memory",
            "-LOADING Redis is loading the dataset in memory",
            "+PONG",
        ]);
        let clock = TestClock(AtomicU64::new(0));
        let alive = || true;
        assert!(wait_until_loaded(
            port,
            Some("secret"),
            &alive,
            &clock,
            Duration::ZERO
        ));
    }

    #[test]
    fn the_wait_ends_at_the_limit_or_when_the_process_ends() {
        let port = fake_redis(vec!["-LOADING Redis is loading the dataset in memory"]);
        // Far past the 15 s of before, still loading: still waiting.
        let clock = TestClock(AtomicU64::new(10 * 60));
        let checks = AtomicU64::new(0);
        let alive = || checks.fetch_add(1, Ordering::SeqCst) < 3;
        assert!(!wait_until_loaded(
            port,
            None,
            &alive,
            &clock,
            Duration::ZERO
        ));
        assert_eq!(
            checks.load(Ordering::SeqCst),
            4,
            "it stopped before the process ended"
        );

        // At 20 minutes the wait ends though the process is alive.
        let clock = TestClock(AtomicU64::new(20 * 60));
        let alive = || true;
        assert!(!wait_until_loaded(
            port,
            None,
            &alive,
            &clock,
            Duration::ZERO
        ));
    }
}
