//! Native Linux Kafka process selection and bounded, identity-checked signals.
use std::{fs, io, path::PathBuf};

use clap::Args as ClapArgs;
use serde::Serialize;
use zeroize::{Zeroize, Zeroizing};

use crate::{
    error::{Error, Result},
    output::{self, OutputFormat},
};

/// Select local Kafka JVM processes without invoking shell helpers.
#[derive(Debug, ClapArgs)]
pub struct Args {
    /// Match node.id; takes precedence over process-role as in Kafka's script.
    #[arg(long)]
    pub node_id: Option<i32>,
    /// Match the complete process.roles property, for example broker,controller.
    #[arg(long)]
    pub process_role: Option<String>,
    /// Restrict selection to explicit positive PIDs (native safety extension).
    #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
    pub pid: Vec<i32>,
    /// POSIX signal name or number. SIGNAL is read, never modified.
    #[arg(long, env = "SIGNAL", default_value = "TERM")]
    pub signal: String,
    /// Send signals; the unified command otherwise previews selected processes.
    #[arg(long)]
    pub execute: bool,
}

#[derive(Serialize)]
struct Row {
    pid: i32,
    signal: i32,
    status: &'static str,
    error: Option<String>,
}

struct Process {
    pid: i32,
    started: u64,
    config: PathBuf,
    overrides: Vec<(String, String)>,
}

#[cfg(target_os = "linux")]
fn signal_number(name: &str) -> Result<i32> {
    let upper = name.to_ascii_uppercase();
    let name = upper.strip_prefix("SIG").unwrap_or(&upper);
    let value = match name {
        "HUP" => libc::SIGHUP,
        "INT" => libc::SIGINT,
        "QUIT" => libc::SIGQUIT,
        "ILL" => libc::SIGILL,
        "ABRT" | "IOT" => libc::SIGABRT,
        "TRAP" => libc::SIGTRAP,
        "BUS" => libc::SIGBUS,
        "FPE" => libc::SIGFPE,
        "KILL" => libc::SIGKILL,
        "SEGV" => libc::SIGSEGV,
        "PIPE" => libc::SIGPIPE,
        "ALRM" => libc::SIGALRM,
        "TERM" => libc::SIGTERM,
        "USR1" => libc::SIGUSR1,
        "USR2" => libc::SIGUSR2,
        "STOP" => libc::SIGSTOP,
        "CONT" => libc::SIGCONT,
        "CHLD" | "CLD" => libc::SIGCHLD,
        "TSTP" => libc::SIGTSTP,
        "TTIN" => libc::SIGTTIN,
        "TTOU" => libc::SIGTTOU,
        "URG" => libc::SIGURG,
        "XCPU" => libc::SIGXCPU,
        "XFSZ" => libc::SIGXFSZ,
        "VTALRM" => libc::SIGVTALRM,
        "PROF" => libc::SIGPROF,
        "WINCH" => libc::SIGWINCH,
        "IO" | "POLL" => libc::SIGIO,
        "PWR" => libc::SIGPWR,
        "SYS" | "UNUSED" => libc::SIGSYS,
        #[cfg(target_os = "linux")]
        _ if name.starts_with("RTMIN") || name.starts_with("RTMAX") => realtime_signal(name)?,
        _ => name
            .parse::<i32>()
            .map_err(|_| Error::Usage("invalid POSIX signal".into()))?,
    };
    if !(0..=64).contains(&value) {
        return Err(Error::Usage("signal must be in 0..=64".into()));
    }
    Ok(value)
}

#[cfg(target_os = "linux")]
fn realtime_signal(name: &str) -> Result<i32> {
    let minimum = libc::SIGRTMIN();
    let maximum = libc::SIGRTMAX();
    let offset = |tail: &str, separator: char| -> Result<i32> {
        if tail.is_empty() {
            return Ok(0);
        }
        tail.strip_prefix(separator)
            .and_then(|value| value.parse::<u32>().ok())
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| Error::Usage("invalid realtime signal".into()))
    };
    let value = if let Some(tail) = name.strip_prefix("RTMIN") {
        minimum.checked_add(offset(tail, '+')?)
    } else {
        maximum.checked_sub(offset(name.strip_prefix("RTMAX").unwrap_or(""), '-')?)
    };
    value
        .filter(|value| (minimum..=maximum).contains(value))
        .ok_or_else(|| Error::Usage("invalid realtime signal".into()))
}

#[cfg(not(target_os = "linux"))]
fn signal_number(_name: &str) -> Result<i32> {
    Err(Error::Unsupported(
        "native server-stop requires Linux".into(),
    ))
}

fn started(pid: i32) -> io::Result<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
    stat.rsplit_once(')')
        .and_then(|(_, fields)| fields.split_whitespace().nth(19))
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid process stat"))
}

fn main_position(args: &[&[u8]]) -> Option<usize> {
    let mut position = 1;
    while let Some(argument) = args.get(position) {
        if matches!(*argument, b"-jar" | b"-m" | b"--module") {
            return None;
        }
        if matches!(
            *argument,
            b"-cp"
                | b"-classpath"
                | b"--class-path"
                | b"-p"
                | b"--module-path"
                | b"--upgrade-module-path"
                | b"--add-modules"
                | b"--limit-modules"
                | b"--add-reads"
                | b"--add-exports"
                | b"--add-opens"
                | b"--patch-module"
                | b"--enable-native-access"
                | b"--source"
        ) {
            position += 2;
        } else if argument.starts_with(b"-") {
            position += 1;
        } else {
            return (*argument == b"kafka.Kafka").then_some(position);
        }
    }
    None
}

fn process(pid: i32) -> io::Result<Option<Process>> {
    let original_start = started(pid)?;
    let directory = PathBuf::from(format!("/proc/{pid}"));
    let executable = fs::read_link(directory.join("exe"))?;
    if executable
        .file_name()
        .is_none_or(|name| !matches!(name.to_str(), Some("java" | "java (deleted)")))
    {
        return Ok(None);
    }
    // JVM options may contain unrelated credentials; never retain raw argv.
    let bytes = Zeroizing::new(fs::read(directory.join("cmdline"))?);
    let args = bytes.split(|byte| *byte == 0).collect::<Vec<_>>();
    let Some(main) = main_position(&args) else {
        return Ok(None);
    };
    let config = args
        .get(main + 1)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Kafka process has no configuration path",
            )
        })?;
    #[cfg(unix)]
    let config = {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(std::ffi::OsStr::from_bytes(config))
    };
    #[cfg(not(unix))]
    let config = PathBuf::from(String::from_utf8_lossy(config).into_owned());
    let config = if config.is_absolute() {
        config
    } else {
        fs::read_link(directory.join("cwd"))?.join(config)
    };
    let overrides = overrides(&args[main + 2..]);
    if started(pid)? != original_start {
        return Err(io::Error::other(
            "process identity changed during discovery",
        ));
    }
    Ok(Some(Process {
        pid,
        started: original_start,
        config,
        overrides,
    }))
}

fn overrides(args: &[&[u8]]) -> Vec<(String, String)> {
    let mut result = Vec::new();
    for (index, argument) in args.iter().enumerate() {
        let value = if *argument == b"--override" {
            args.get(index + 1).copied()
        } else {
            argument.strip_prefix(b"--override=")
        };
        if let Some(value) = value.and_then(|value| std::str::from_utf8(value).ok())
            && let Some((key, value)) = value.split_once('=')
            && matches!(key, "node.id" | "process.roles")
        {
            result.push((key.into(), value.into()));
        }
    }
    result
}

fn selected(process: &Process, args: &Args) -> Result<bool> {
    if args.node_id.is_none() && args.process_role.is_none() {
        return Ok(true);
    }
    let mut properties = crate::config::load_properties(&process.config).map_err(|_| {
        Error::Config(format!(
            "cannot read Kafka selection properties for PID {}",
            process.pid
        ))
    })?;
    for (key, value) in &process.overrides {
        properties.insert(key.clone(), value.clone());
    }
    let result = args.node_id.map_or_else(
        || properties.get("process.roles") == args.process_role.as_ref(),
        |id| {
            properties
                .get("node.id")
                .is_some_and(|value| value.parse::<i32>() == Ok(id))
        },
    );
    // A server properties file may contain credentials unrelated to selection.
    for value in properties.values_mut() {
        value.zeroize();
    }
    Ok(result)
}

#[cfg(target_os = "linux")]
#[expect(
    unsafe_code,
    reason = "Linux pidfd and kill APIs require narrow FFI; handles are owned and PID identity is revalidated"
)]
fn send(process: &Process, signal: i32) -> io::Result<()> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    // pidfd binds signalling to a process instance rather than a reusable PID.
    let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, process.pid, 0_u32) };
    if raw >= 0 {
        let raw = i32::try_from(raw).map_err(|_| io::Error::other("invalid pidfd"))?;
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        if started(process.pid)? != process.started {
            return Err(io::Error::other(
                "process identity changed; refusing signal",
            ));
        }
        let result = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                fd.as_raw_fd(),
                signal,
                std::ptr::null::<libc::siginfo_t>(),
                0_u32,
            )
        };
        return if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        };
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(libc::ENOSYS) {
        return Err(error);
    }
    // CentOS7's older kernel lacks pidfd. Revalidate immediately before kill;
    // the remaining kernel PID-reuse race is explicitly documented.
    if started(process.pid)? != process.started {
        return Err(io::Error::other(
            "process identity changed; refusing signal",
        ));
    }
    if unsafe { libc::kill(process.pid, signal) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Preview or signal selected local Kafka processes. Linux only; no JVM is launched.
pub fn execute(args: &Args, format: OutputFormat) -> Result<()> {
    if !cfg!(target_os = "linux") {
        return Err(Error::Unsupported(
            "native server-stop requires Linux /proc".into(),
        ));
    }
    let signal = signal_number(&args.signal)?;
    let mut targets = Vec::new();
    // Resolve and validate the entire selection before sending the first signal.
    for entry in fs::read_dir("/proc")? {
        let entry = entry?;
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|value| value.parse::<i32>().ok())
        else {
            continue;
        };
        if !args.pid.is_empty() && !args.pid.contains(&pid) {
            continue;
        }
        match process(pid) {
            Ok(Some(target)) if selected(&target, args)? => targets.push(target),
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                ) => {}
            Err(error) => return Err(error.into()),
        }
    }
    targets.sort_by_key(|process| process.pid);
    if args.node_id.is_some() && args.process_role.is_some() {
        eprintln!("node-id takes precedence over process-role");
    }
    let rows = targets
        .iter()
        .map(|target| {
            let result: io::Result<()> = if args.execute {
                #[cfg(target_os = "linux")]
                {
                    send(target, signal)
                }
                #[cfg(not(target_os = "linux"))]
                {
                    Err(io::Error::other("Linux only"))
                }
            } else {
                Ok(())
            };
            Row {
                pid: target.pid,
                signal,
                status: if result.is_err() {
                    "FAILED"
                } else if args.execute {
                    "SIGNALLED"
                } else {
                    "PREVIEW"
                },
                error: result.err().map(|error| error.to_string()),
            }
        })
        .collect::<Vec<_>>();
    output::write_value(format, "server-stop", &rows, |rows| {
        output::table(
            ["PID", "SIGNAL", "STATUS", "ERROR"],
            rows.iter().map(|row| {
                [
                    row.pid.to_string(),
                    row.signal.to_string(),
                    row.status.into(),
                    row.error.clone().unwrap_or_else(|| "-".into()),
                ]
            }),
        )
    })?;
    let failed = rows.iter().filter(|row| row.error.is_some()).count();
    if rows.is_empty() {
        return Err(Error::Io(io::Error::new(
            io::ErrorKind::NotFound,
            "No kafka server to stop",
        )));
    }
    if failed > 0 {
        return Err(Error::Partial {
            failed,
            total: rows.len(),
        });
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn signal_names_and_numbers_are_checked_without_executing_commands() {
        assert_eq!(signal_number("sigterm").unwrap(), libc::SIGTERM);
        assert_eq!(signal_number("0").unwrap(), 0);
        assert!(signal_number("TERM; touch /tmp/no").is_err());
        assert!(signal_number("-1").is_err());
        assert!(signal_number("65").is_err());
        assert_eq!(signal_number("RTMIN+1").unwrap(), libc::SIGRTMIN() + 1);
        assert!(signal_number("RTMAX+1").is_err());
        assert!(signal_number("RTMIN1").is_err());
    }

    #[test]
    fn own_process_identity_is_read_without_signalling() {
        let pid = i32::try_from(std::process::id()).unwrap();
        assert!(started(pid).unwrap() > 0);
        assert!(process(pid).unwrap().is_none());
    }

    #[test]
    fn main_class_is_not_confused_with_classpath_or_application_arguments() {
        assert_eq!(
            main_position(&[
                b"java",
                b"-cp",
                b"libs/*",
                b"-Xmx128m",
                b"kafka.Kafka",
                b"server.properties"
            ]),
            Some(4)
        );
        assert_eq!(
            main_position(&[
                b"java",
                b"-cp",
                b"kafka.Kafka",
                b"OtherMain",
                b"kafka.Kafka"
            ]),
            None
        );
        assert_eq!(
            main_position(&[b"java", b"-jar", b"server.jar", b"kafka.Kafka"]),
            None
        );
        assert_eq!(
            main_position(&[b"java", b"OtherMain", b"kafka.Kafka"]),
            None
        );
    }

    #[test]
    fn only_selection_overrides_are_retained_in_original_order() {
        assert_eq!(
            overrides(&[
                b"--override",
                b"node.id=3",
                b"--override=node.id=4",
                b"--override",
                b"sasl.password=not-retained",
                b"--override=process.roles=broker"
            ]),
            vec![
                ("node.id".into(), "3".into()),
                ("node.id".into(), "4".into()),
                ("process.roles".into(), "broker".into())
            ]
        );
    }
}
