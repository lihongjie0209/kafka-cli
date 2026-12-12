//! Native Trogdor REST clients. Java task execution remains on the remote server.

use std::{fmt::Write as _, io::Read, time::Duration};

use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{
    error::{Error, Result},
    java_pattern::JavaPattern,
    output::{self, OutputFormat},
};

#[path = "trogdor_http.rs"]
mod http;

/// Native coordinator and agent REST client arguments.
#[derive(clap::Args)]
pub struct Args {
    /// Apply a mutation; otherwise print a preview without contacting the server.
    #[arg(long, global = true)]
    pub execute: bool,
    /// Inherited root verbosity, supplied by the command dispatcher.
    #[arg(skip)]
    pub verbose: bool,
    /// Client mode; agent/coordinator server modes require the JVM runtime.
    #[command(subcommand)]
    pub mode: Mode,
}

impl std::fmt::Debug for Args {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output
            .debug_struct("TrogdorArgs")
            .field("execute", &self.execute)
            .finish_non_exhaustive()
    }
}

/// Supported native client modes and explicit JVM server boundaries.
#[derive(clap::Subcommand)]
pub enum Mode {
    /// Call the coordinator's public REST API.
    Client(Client),
    /// Call the agent's public REST API.
    AgentClient(AgentClient),
    /// Agent server startup requires the Java Trogdor runtime.
    Agent(Server),
    /// Coordinator server startup requires the Java Trogdor runtime.
    Coordinator(Server),
}

/// Arguments accepted only to report the explicit server-runtime boundary.
#[derive(clap::Args)]
pub struct Server {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    arguments: Vec<std::ffi::OsString>,
}

#[derive(clap::Args)]
struct Endpoint {
    /// Host:port of the remote REST service (IPv6 requires brackets).
    #[arg(long, short = 't', global = true)]
    target: Option<String>,
    /// Print the full raw server JSON response.
    #[arg(long, global = true)]
    json: bool,
}

/// Coordinator client action arguments.
#[derive(clap::Args)]
pub struct Client {
    #[command(flatten)]
    endpoint: Endpoint,
    #[command(subcommand)]
    action: ClientAction,
}

#[derive(clap::Subcommand)]
#[command(rename_all = "camelCase")]
enum ClientAction {
    Uptime,
    Status,
    ShowTask {
        #[arg(long, short = 'i')]
        id: String,
        #[arg(long = "show-status", short = 'S')]
        show_status: bool,
    },
    ShowTasks {
        #[arg(long, short = 'i', conflicts_with = "id_pattern")]
        id: Vec<String>,
        #[arg(long = "id-pattern")]
        id_pattern: Option<String>,
        #[arg(long, short = 's', value_parser = ["PENDING", "RUNNING", "STOPPING", "DONE"])]
        state: Option<String>,
    },
    CreateTask {
        #[arg(long, short = 'i')]
        id: String,
        #[arg(long, short = 's')]
        spec: String,
    },
    StopTask {
        #[arg(long, short = 'i')]
        id: String,
    },
    DestroyTask {
        #[arg(long, short = 'i')]
        id: String,
    },
    Shutdown,
}

/// Agent client action arguments.
#[derive(clap::Args)]
pub struct AgentClient {
    #[command(flatten)]
    endpoint: Endpoint,
    #[command(subcommand)]
    action: AgentAction,
}

#[derive(clap::Subcommand)]
#[command(rename_all = "camelCase")]
enum AgentAction {
    Uptime,
    Status,
    CreateWorker {
        #[arg(
            long = "workerId",
            visible_alias = "worker-id",
            allow_hyphen_values = true
        )]
        worker_id: i64,
        #[arg(long = "taskId", visible_alias = "task-id")]
        task_id: String,
        #[arg(long, short = 's')]
        spec: String,
    },
    StopWorker {
        #[arg(
            long = "workerId",
            visible_alias = "worker-id",
            allow_hyphen_values = true
        )]
        worker_id: i64,
    },
    DestroyWorker {
        #[arg(
            long = "workerId",
            visible_alias = "worker-id",
            allow_hyphen_values = true
        )]
        worker_id: i64,
    },
    Shutdown,
}

struct Request {
    action: &'static str,
    method: &'static str,
    path: String,
    body: Option<http::Json>,
    pattern: Option<JavaPattern>,
    details: bool,
}

fn request(
    action: &'static str,
    method: &'static str,
    path: impl Into<String>,
    body: Option<Value>,
) -> Request {
    Request {
        action,
        method,
        path: path.into(),
        body: body.map(http::Json),
        pattern: None,
        details: false,
    }
}

fn encode(value: &str) -> String {
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            result.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
}

fn target(endpoint: &Endpoint) -> Result<&str> {
    let target = endpoint
        .target
        .as_deref()
        .ok_or_else(|| Error::Usage("--target/-t is required".into()))?;
    if target
        .bytes()
        .any(|byte| byte.is_ascii_control() || b"/?#@\\ ".contains(&byte))
    {
        return Err(Error::Usage(
            "target must be a host:port authority without credentials, path or query".into(),
        ));
    }
    let (host, port) = target
        .rsplit_once(':')
        .ok_or_else(|| Error::Usage("target requires host:port".into()))?;
    if host.is_empty() || port.parse::<u16>().ok().is_none_or(|port| port == 0) {
        return Err(Error::Usage("invalid target host or port".into()));
    }
    if host.contains(':')
        && host
            .strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'))
            .and_then(|host| host.parse::<std::net::Ipv6Addr>().ok())
            .is_none()
    {
        return Err(Error::Usage(
            "IPv6 target requires a valid bracketed address".into(),
        ));
    }
    Ok(target)
}

fn strip_comments(bytes: &mut [u8]) -> Result<()> {
    let (mut at, mut quoted, mut escaped) = (0, false, false);
    while at < bytes.len() {
        if quoted {
            if escaped {
                escaped = false;
            } else if bytes[at] == b'\\' {
                escaped = true;
            } else if bytes[at] == b'"' {
                quoted = false;
            }
            at += 1;
        } else if bytes[at] == b'"' {
            quoted = true;
            at += 1;
        } else if bytes.get(at..at + 2) == Some(b"//") {
            while at < bytes.len() && bytes[at] != b'\n' {
                bytes[at] = b' ';
                at += 1;
            }
        } else if bytes.get(at..at + 2) == Some(b"/*") {
            bytes[at..at + 2].fill(b' ');
            at += 2;
            while at + 1 < bytes.len() && bytes.get(at..at + 2) != Some(b"*/") {
                bytes[at] = b' ';
                at += 1;
            }
            if at + 1 >= bytes.len() {
                return Err(Error::Usage("unterminated JSON comment".into()));
            }
            bytes[at..at + 2].fill(b' ');
            at += 2;
        } else {
            at += 1;
        }
    }
    Ok(())
}

fn spec(argument: &str) -> Result<http::Json> {
    let mut bytes = Zeroizing::new(Vec::new());
    if argument.trim_start().starts_with('{') {
        if argument.len() > http::REQUEST_LIMIT {
            return Err(Error::Usage("task spec exceeds 8 MiB".into()));
        }
        bytes.extend_from_slice(argument.as_bytes());
    } else {
        let file = std::fs::File::open(argument)?;
        if !file.metadata()?.is_file() {
            return Err(Error::Usage("task spec must be a regular file".into()));
        }
        file.take((http::REQUEST_LIMIT + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > http::REQUEST_LIMIT {
            return Err(Error::Usage("task spec exceeds 8 MiB".into()));
        }
    }
    strip_comments(&mut bytes)?;
    let value = http::Json(serde_json::from_slice(&bytes)?);
    if !value.is_object() {
        return Err(Error::Usage("TaskSpec must be a JSON object".into()));
    }
    Ok(value)
}

fn task_body(id: &str, input: &str, worker: Option<i64>) -> Result<Value> {
    let mut spec = spec(input)?;
    let mut body = worker.map_or_else(
        || json!({"id":id}),
        |worker_id| json!({"workerId":worker_id,"taskId":id}),
    );
    body["spec"] = std::mem::take(&mut spec.0);
    Ok(body)
}

fn client_request(action: &ClientAction) -> Result<Request> {
    Ok(match action {
        ClientAction::Uptime => request("uptime", "GET", "/coordinator/uptime", None),
        ClientAction::Status => request("status", "GET", "/coordinator/status", None),
        ClientAction::ShowTask { id, show_status } => {
            let mut result = request(
                "showTask",
                "GET",
                format!("/coordinator/tasks/{}", encode(id)),
                None,
            );
            result.details = *show_status;
            result
        }
        ClientAction::ShowTasks {
            id,
            id_pattern,
            state,
        } => {
            let mut path = String::from(
                "/coordinator/tasks?firstStartMs=0&lastStartMs=0&firstEndMs=0&lastEndMs=0",
            );
            for id in id {
                let _ = write!(path, "&taskId={}", encode(id));
            }
            if let Some(state) = state {
                let _ = write!(path, "&state={}", encode(state));
            }
            let mut result = request("showTasks", "GET", path, None);
            result.pattern = id_pattern.as_deref().map(JavaPattern::new).transpose()?;
            result
        }
        ClientAction::CreateTask { id, spec: input } => request(
            "createTask",
            "POST",
            "/coordinator/task/create",
            Some(task_body(id, input, None)?),
        ),
        ClientAction::StopTask { id } => request(
            "stopTask",
            "PUT",
            "/coordinator/task/stop",
            Some(json!({"id": id})),
        ),
        ClientAction::DestroyTask { id } => request(
            "destroyTask",
            "DELETE",
            format!("/coordinator/tasks?taskId={}", encode(id)),
            None,
        ),
        ClientAction::Shutdown => request(
            "shutdown",
            "PUT",
            "/coordinator/shutdown",
            Some(json!({"stopAgents": false})),
        ),
    })
}

fn agent_request(action: &AgentAction) -> Result<Request> {
    Ok(match action {
        AgentAction::Uptime => request("uptime", "GET", "/agent/uptime", None),
        AgentAction::Status => request("status", "GET", "/agent/status", None),
        AgentAction::CreateWorker {
            worker_id,
            task_id,
            spec: input,
        } => request(
            "createWorker",
            "POST",
            "/agent/worker/create",
            Some(task_body(task_id, input, Some(*worker_id))?),
        ),
        AgentAction::StopWorker { worker_id } => request(
            "stopWorker",
            "PUT",
            "/agent/worker/stop",
            Some(json!({"workerId":worker_id})),
        ),
        AgentAction::DestroyWorker { worker_id } => request(
            "destroyWorker",
            "DELETE",
            format!("/agent/worker?workerId={worker_id}"),
            None,
        ),
        AgentAction::Shutdown => request("shutdown", "PUT", "/agent/shutdown", None),
    })
}

/// Executes the remote REST client; mutations require explicit `--execute`.
pub fn execute(args: &Args, format: OutputFormat, budget: Duration) -> Result<()> {
    let (endpoint, mut request) = match &args.mode {
        Mode::Client(client) => (&client.endpoint, client_request(&client.action)?),
        Mode::AgentClient(client) => (&client.endpoint, agent_request(&client.action)?),
        Mode::Agent(server) | Mode::Coordinator(server) => {
            let _ = &server.arguments;
            return Err(Error::Unsupported("Trogdor agent/coordinator server startup and Java TaskSpec execution require the Java runtime; use client or agent-client to administer an existing REST service".into()));
        }
    };
    request.details |= args.verbose;
    let target = target(endpoint)?;
    if request.method != "GET" && !args.execute {
        let preview = http::Json(
            json!({"status":"PREVIEW", "action":request.action,"target":target,"method":request.method,"path":request.path}),
        );
        return write_response(endpoint.json, format, &preview, &request);
    }
    let response = http::request(
        target,
        request.method,
        &request.path,
        request.body.as_ref().map(|body| &body.0),
        budget,
    )
    .map_err(|error| Error::Io(std::io::Error::other(error)))?;
    let response = if request.action == "showTasks" {
        filter_tasks(response, request.pattern.as_ref())?
    } else {
        response
    };
    write_response(endpoint.json, format, &response, &request)?;
    if request.action == "showTasks"
        && response
            .get("tasks")
            .and_then(Value::as_object)
            .is_none_or(serde_json::Map::is_empty)
    {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "No matching tasks found",
        )));
    }
    Ok(())
}

fn filter_tasks(response: http::Json, pattern: Option<&JavaPattern>) -> Result<http::Json> {
    let Some(tasks) = response.get("tasks").and_then(Value::as_object) else {
        // The official NON_EMPTY serializer omits an empty tasks map entirely.
        if response.as_object().is_some_and(serde_json::Map::is_empty) {
            return Ok(response);
        }
        return Err(Error::Usage("invalid Trogdor tasks response".into()));
    };
    let Some(pattern) = pattern else {
        return Ok(response);
    };
    let mut filtered = http::Json(json!({}));
    for (id, task) in tasks {
        if pattern.is_match(id)? {
            if filtered.get("tasks").is_none() {
                filtered.0["tasks"] = json!({});
            }
            filtered.0["tasks"][id] = task.clone();
        }
    }
    Ok(filtered)
}

fn write_response(
    raw: bool,
    format: OutputFormat,
    response: &Value,
    request: &Request,
) -> Result<()> {
    if raw {
        let encoded = Zeroizing::new(serde_json::to_string(response)?);
        println!("{}", encoded.as_str());
        return Ok(());
    }
    output::write_value(format, "trogdor", response, |response| {
        let mut table = comfy_table::Table::new();
        table.set_header(["ID / FIELD", "STATE / VALUE", "TASK TYPE"]);
        if let Some(tasks) = response
            .get("tasks")
            .or_else(|| response.get("workers"))
            .and_then(Value::as_object)
        {
            for (id, task) in tasks {
                table.add_row([
                    id.clone(),
                    task.get("state").unwrap_or(&Value::Null).to_string(),
                    task["spec"]["class"].as_str().unwrap_or("").to_owned(),
                ]);
            }
        } else if response.get("spec").is_some() && !request.details {
            table.add_row([
                "task".into(),
                response["state"].to_string(),
                response["spec"]["class"].as_str().unwrap_or("").to_owned(),
            ]);
        } else if let Some(fields) = response.as_object() {
            for (key, value) in fields {
                table.add_row([key.clone(), value.to_string(), String::new()]);
            }
            if fields.is_empty() {
                table.add_row([request.action, "ACCEPTED", ""]);
            }
        }
        table.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Root {
        #[command(flatten)]
        args: Args,
    }

    #[test]
    fn real_worker_id_is_an_i64_and_mutations_default_to_preview() {
        let root = Root::try_parse_from([
            "test",
            "agent-client",
            "stopWorker",
            "--workerId",
            "-9223372036854775808",
            "--target",
            "[::1]:8888",
        ])
        .unwrap();
        assert!(!root.args.execute);
        let Mode::AgentClient(client) = root.args.mode else {
            panic!("agent client");
        };
        assert!(matches!(
            client.action,
            AgentAction::StopWorker {
                worker_id: i64::MIN
            }
        ));
        assert_eq!(target(&client.endpoint).unwrap(), "[::1]:8888");
    }

    #[test]
    fn target_credentials_paths_and_unbracketed_ipv6_are_refused() {
        for address in [
            "user:pass@host:80",
            "host:80/path",
            "host:0",
            "::1:8888",
            "host:80?x",
        ] {
            assert!(
                target(&Endpoint {
                    target: Some(address.into()),
                    json: false
                })
                .is_err()
            );
        }
        assert_eq!(encode("a/b?#+ 中"), "a%2Fb%3F%23%2B%20%E4%B8%AD");
    }

    #[test]
    fn camelcase_actions_keep_java_hyphen_flags_and_inherit_global_verbosity() {
        let root = Root::try_parse_from([
            "test",
            "client",
            "showTasks",
            "--target",
            "localhost:80",
            "--id-pattern",
            "native-.*",
        ])
        .unwrap();
        let Mode::Client(client) = root.args.mode else {
            panic!("coordinator client");
        };
        assert!(matches!(
            client.action,
            ClientAction::ShowTasks {
                id_pattern: Some(_),
                ..
            }
        ));
        let root = crate::cli::Cli::try_parse_from([
            "kafka",
            "--verbose",
            "trogdor",
            "client",
            "showTask",
            "--target",
            "localhost:80",
            "--id",
            "native-one",
            "--show-status",
        ])
        .unwrap();
        assert_eq!(root.verbose, 1);
        let crate::cli::Command::Trogdor(args) = root.command else {
            panic!("Trogdor command");
        };
        let Mode::Client(client) = args.mode else {
            panic!("coordinator client");
        };
        assert!(matches!(
            client.action,
            ClientAction::ShowTask {
                show_status: true,
                ..
            }
        ));
    }

    #[test]
    fn task_json_comments_do_not_change_string_content() {
        let input = r#"{/*comment*/"url":"http://host/*literal*/",//line
            "durationMs":5}"#;
        let value = spec(input).unwrap();
        assert_eq!(value["url"], "http://host/*literal*/");
        assert_eq!(value["durationMs"], 5);
        assert!(spec("{/*unfinished").is_err());
    }

    #[test]
    fn omitted_and_filtered_empty_task_maps_preserve_original_json() {
        for value in [
            json!({}),
            json!({"tasks":{"native-one":{"state":"RUNNING"}}}),
        ] {
            let filtered =
                filter_tasks(http::Json(value), Some(&JavaPattern::new("other").unwrap())).unwrap();
            assert_eq!(filtered.0, json!({}));
        }
        assert!(filter_tasks(http::Json(json!({"tasks":[]})), None).is_err());
    }
}
