//! Native metadata snapshot reader and filesystem-like shell.
//!
//! Apache Kafka's image node and shell command implementations define the path
//! contract. Java is used only by development fixtures, never by this module.

#[path = "metadata_shell_image.rs"]
mod image;
#[cfg(unix)]
#[path = "metadata_shell_terminal.rs"]
mod terminal;

use std::{
    borrow::Cow,
    collections::{BTreeMap, VecDeque},
    fs::File,
    io::{self, BufRead, IsTerminal, Read, Write},
    path::Path,
};

use crate::{
    cli::MetadataShellArgs,
    dump_log::{decode_batch, offline_decoder},
    error::{Error, Result},
};

#[derive(Clone, Debug)]
enum Node {
    Directory(BTreeMap<String, Self>),
    Leaf(String),
}

impl Node {
    const fn directory() -> Self {
        Self::Directory(BTreeMap::new())
    }

    fn insert(&mut self, name: impl Into<String>, node: Self) {
        if let Self::Directory(children) = self {
            children.insert(name.into(), node);
        }
    }

    fn children(&self) -> Vec<&str> {
        let Self::Directory(children) = self else {
            return Vec::new();
        };
        let mut names = children.keys().map(String::as_str).collect::<Vec<_>>();
        // Java String.compareTo orders UTF-16 code units, including non-BMP names.
        names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        names
    }

    fn print(&self, out: &mut impl Write, depth: usize) -> Result<()> {
        if depth > 64 {
            return Err(Error::Config(
                "metadata image exceeds 64 path levels".into(),
            ));
        }
        let indent = "  ".repeat(depth);
        match self {
            Self::Leaf(text) => writeln!(out, "{indent}{text}")?,
            Self::Directory(children) => {
                for name in self.children() {
                    writeln!(out, "{indent}{name}:")?;
                    children[name].print(out, depth + 1)?;
                }
            }
        }
        Ok(())
    }
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Config(message.into())
}

fn metadata_release(level: i64) -> Result<&'static str> {
    crate::storage_tool::metadata_release(
        i16::try_from(level).map_err(|_| invalid("metadata version outside int16 range"))?,
    )
}

fn load_snapshot(path: &Path) -> Result<Node> {
    const MAX_BATCH: usize = 64 * 1024 * 1024;
    const MAX_FILE: u64 = 512 * 1024 * 1024;
    let mut file = File::open(path)?;
    if file.metadata()?.len() > MAX_FILE {
        return Err(invalid("metadata snapshot exceeds 512 MiB safety limit"));
    }
    let mut image = image::Image::new();
    let mut header_seen = false;
    let mut footer_seen = false;
    let mut position = 0_u64;
    loop {
        let mut header = [0_u8; 12];
        if file.read(&mut header[..1])? == 0 {
            break;
        }
        file.read_exact(&mut header[1..]).map_err(|e| {
            invalid(format!(
                "truncated snapshot batch header at {position}: {e}"
            ))
        })?;
        let length = i32::from_be_bytes(
            header[8..12]
                .try_into()
                .map_err(|_| invalid("batch length"))?,
        );
        let length =
            usize::try_from(length).map_err(|_| invalid("negative snapshot batch length"))?;
        if !(49..=MAX_BATCH - 12).contains(&length) {
            return Err(invalid("snapshot batch length outside 49..64 MiB"));
        }
        let mut bytes = vec![0_u8; length + 12];
        bytes[..12].copy_from_slice(&header);
        file.read_exact(&mut bytes[12..])
            .map_err(|e| invalid(format!("truncated snapshot batch at {position}: {e}")))?;
        if bytes[16] != 2 {
            return Err(invalid("metadata snapshot requires record batch magic 2"));
        }
        // The shared decoder bounds Xerial Snappy at 64 MiB; the vendored
        // protocol decoder bounds gzip/raw Snappy/LZ4/Zstd at 128 MiB.
        let batch = decode_batch(&bytes)?;
        let records = batch
            .decode_all()
            .map_err(|e| invalid(format!("snapshot records: {e}")))?;
        if records.is_empty() {
            return Err(invalid("empty metadata snapshot batch"));
        }
        if !batch.attributes.is_control_batch {
            let offset = batch
                .base_offset
                .checked_add(i64::from(batch.last_offset_delta))
                .ok_or_else(|| invalid("metadata batch offset overflow"))?;
            image.provenance(offset, batch.partition_leader_epoch, batch.max_timestamp);
        }
        for record in records {
            if footer_seen {
                return Err(invalid("records after metadata snapshot footer"));
            }
            if batch.attributes.is_control_batch {
                let control = offline_decoder::validate_control(
                    record.key.as_deref(),
                    record.value.as_deref(),
                )?;
                match control["type"].as_str() {
                    Some("SnapshotHeaderRecord") => {
                        if header_seen || position != 0 {
                            return Err(invalid("duplicate or misplaced metadata snapshot header"));
                        }
                        header_seen = true;
                    }
                    Some("SnapshotFooterRecord") => {
                        if !header_seen {
                            return Err(invalid("metadata snapshot footer before header"));
                        }
                        footer_seen = true;
                    }
                    Some("KRaftVersionRecord" | "VotersRecord") if header_seen => {}
                    _ => return Err(invalid("unexpected metadata snapshot control record")),
                }
            } else {
                if !header_seen {
                    return Err(invalid("metadata record before snapshot header"));
                }
                let record = offline_decoder::decode(
                    "cluster",
                    record.key.as_deref(),
                    record.value.as_deref(),
                )?;
                image.replay(&record)?;
            }
        }
        if !batch.attributes.is_control_batch {
            image.complete_batch();
        }
        position += bytes.len() as u64;
    }
    if !header_seen || !footer_seen {
        return Err(invalid(
            "incomplete metadata snapshot: header/footer required",
        ));
    }
    image.finish()
}

struct Shell {
    root: Node,
    cwd: String,
    history: VecDeque<String>,
    history_offset: usize,
}

const COMMANDS: [&str; 10] = [
    "cat", "cd", "exit", "find", "help", "history", "ls", "man", "pwd", "tree",
];

enum ReadCommand {
    Line(String),
    Interrupted,
    Eof,
}

impl Shell {
    fn remember(&mut self, line: &str) -> Result<()> {
        // These are Kafka/JLine's actual defaults: ignore leading space,
        // Java trim(), consecutive duplicates, and retain 500 session entries.
        if line.starts_with(' ') {
            return Ok(());
        }
        let line = line.trim_matches(|ch| ch <= '\u{20}');
        if line.is_empty() || self.history.back().is_some_and(|last| last == line) {
            return Ok(());
        }
        self.history.push_back(line.into());
        if self.history.len() > 500 {
            self.history.pop_front();
            self.history_offset = self
                .history_offset
                .checked_add(1)
                .ok_or_else(|| Error::Usage("shell history index overflow".into()))?;
        }
        Ok(())
    }

    #[cfg(unix)]
    fn complete(&self, line: &str) -> Vec<String> {
        let start = line
            .char_indices()
            .rfind(|(_, ch)| shell_whitespace(*ch))
            .map_or(0, |(index, ch)| index + ch.len_utf8());
        let (prefix, word) = line.split_at(start);
        if start == 0 {
            return COMMANDS
                .iter()
                .filter(|name| name.starts_with(word))
                .map(|name| format!("{name} "))
                .collect();
        }
        let directory = word.rfind('/').map_or("", |index| &word[..=index]);
        let Ok(paths) = self.matches(&format!("{word}*")) else {
            return Vec::new();
        };
        paths
            .into_iter()
            .take(1000)
            .filter_map(|path| {
                let name = path.last()?;
                let node = self.node(&path)?;
                let suffix = if matches!(node.as_ref(), Node::Directory(_)) {
                    "/"
                } else {
                    " "
                };
                Some(format!(
                    "{prefix}{directory}{}{suffix}",
                    name.replace(' ', "\\ ")
                ))
            })
            .collect()
    }

    fn node(&self, path: &[String]) -> Option<Cow<'_, Node>> {
        let mut node = &self.root;
        for component in path {
            let Node::Directory(children) = node else {
                return None;
            };
            let Some(child) = children.get(component) else {
                if path.len() == 3
                    && path[0] == "image"
                    && path[1] == "features"
                    && path[2].starts_with("finalized_")
                {
                    return Some(Cow::Owned(Node::Leaf("0".into())));
                }
                return None;
            };
            node = child;
        }
        Some(Cow::Borrowed(node))
    }

    fn matches(&self, target: &str) -> Result<Vec<Vec<String>>> {
        let full = if target.starts_with('/') {
            target.to_owned()
        } else {
            format!("{}/{target}", self.cwd)
        };
        let mut components = Vec::new();
        for component in full.split('/') {
            match component {
                "" | "." => {}
                ".." => {
                    components.pop();
                }
                _ => components.push(component),
            }
        }
        if components.len() > 64 {
            return Err(Error::Usage("metadata path exceeds 64 levels".into()));
        }
        let mut paths = vec![Vec::<String>::new()];
        for component in components {
            let pattern = glob(component);
            let mut next = Vec::new();
            for path in &paths {
                if let Some(pattern) = &pattern {
                    if let Some(node) = self.node(path) {
                        for child in node.children() {
                            if pattern.is_match(child) {
                                let mut resolved = path.clone();
                                resolved.push(child.into());
                                next.push(resolved);
                            }
                        }
                    }
                } else {
                    let mut child = path.clone();
                    child.push(component.into());
                    if self.node(&child).is_some() {
                        next.push(child);
                    }
                }
            }
            paths = next;
        }
        Ok(paths)
    }

    fn find(node: &Node, display: &str, out: &mut impl Write) -> Result<()> {
        writeln!(out, "{display}")?;
        if let Node::Directory(children) = node {
            for child in node.children() {
                let display = if display == "/" {
                    format!("/{child}")
                } else {
                    format!("{display}/{child}")
                };
                Self::find(&children[child], &display, out)?;
            }
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one command dispatcher keeps shared glob/error behavior aligned"
    )]
    fn command(&mut self, words: &[String], out: &mut impl Write) -> Result<bool> {
        let Some(command) = words.first().map(String::as_str) else {
            return Ok(true);
        };
        let arguments = &words[1..];
        if matches!(command, "exit" | "pwd" | "help") && !arguments.is_empty() {
            return Err(Error::Usage(format!("{command}: unexpected arguments")));
        }
        match command {
            "exit" => return Ok(false),
            "pwd" => writeln!(out, "{}", self.cwd)?,
            "help" => {
                out.write_all(include_bytes!("metadata_shell_help.txt"))?;
            }
            "man" => {
                if arguments.len() != 1 {
                    return Err(Error::Usage("man: expected one command".into()));
                }
                let help: serde_json::Value =
                    serde_json::from_str(include_str!("metadata_shell_man.json"))?;
                if let Some(text) = help[&arguments[0]]
                    .as_str()
                    .filter(|_| arguments[0] != "unknown")
                {
                    out.write_all(text.as_bytes())?;
                } else {
                    writeln!(
                        out,
                        "man: unknown command {}. Type help to get a list of commands.",
                        arguments[0]
                    )?;
                }
            }
            "history" => {
                if arguments.len() > 1 {
                    return Err(Error::Usage("history: expected at most one count".into()));
                }
                let count = arguments
                    .first()
                    .map(|count| {
                        count
                            .parse::<i32>()
                            .map_err(|_| Error::Usage("history: count must be an integer".into()))
                    })
                    .transpose()?
                    .unwrap_or(i32::MAX);
                let count = usize::try_from(count.max(0))
                    .map_err(|_| Error::Usage("history count out of range".into()))?;
                let start = self.history.len().saturating_sub(count);
                for (index, line) in self.history.iter().enumerate().skip(start) {
                    let index = self
                        .history_offset
                        .checked_add(index)
                        .ok_or_else(|| Error::Usage("shell history index overflow".into()))?;
                    writeln!(out, "{index:>5}  {line}")?;
                }
            }
            "cat" | "tree" | "find" | "ls" | "cd" => {
                if matches!(command, "cat" | "tree") && arguments.is_empty() {
                    return Err(Error::Usage(format!(
                        "{command}: at least one target is required"
                    )));
                }
                if command == "cd" && arguments.len() > 1 {
                    return Err(Error::Usage("cd: expected at most one target".into()));
                }
                let defaults = [if command == "cd" {
                    "/".to_owned()
                } else {
                    ".".to_owned()
                }];
                let targets = if arguments.is_empty() {
                    defaults.as_slice()
                } else {
                    arguments
                };
                let mut files = Vec::new();
                let mut directories = Vec::new();
                for target in targets {
                    let matches = self.matches(target)?;
                    if matches.is_empty() {
                        let suffix = match command {
                            "cat" | "tree" => "No such file or directory.",
                            "cd" => "no such directory.",
                            _ => "no such file or directory.",
                        };
                        writeln!(out, "{command}: {target}: {suffix}")?;
                    }
                    for path in matches {
                        let Some(node) = self.node(&path) else {
                            continue;
                        };
                        match command {
                            "cat" if matches!(node.as_ref(), Node::Directory(_)) => {
                                writeln!(out, "cat: {target}: Is a directory")?;
                            }
                            "cat" | "tree" => node.print(out, 0)?,
                            "find" => Self::find(&node, target, out)?,
                            "cd" => {
                                if matches!(node.as_ref(), Node::Directory(_)) {
                                    self.cwd = format!("/{}", path.join("/"));
                                } else {
                                    writeln!(out, "cd: {target}: not a directory.")?;
                                }
                            }
                            "ls" => {
                                let name = path.last().map_or("/", String::as_str).to_owned();
                                if matches!(node.as_ref(), Node::Directory(_)) {
                                    directories.push((
                                        name,
                                        node.children()
                                            .into_iter()
                                            .map(str::to_owned)
                                            .collect::<Vec<_>>(),
                                    ));
                                } else {
                                    files.push(name);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                let intro = !files.is_empty() || directories.len() > 1;
                let mut blank = !files.is_empty();
                for file in files {
                    writeln!(out, "{file}")?;
                }
                for (name, children) in directories {
                    if children.is_empty() {
                        continue;
                    }
                    if intro {
                        if blank {
                            writeln!(out)?;
                        }
                        writeln!(out, "{name}:")?;
                        blank = true;
                    }
                    for child in children {
                        writeln!(out, "{child}")?;
                    }
                }
            }
            _ => {
                return Err(Error::Usage(format!(
                    "unknown metadata shell command: {command}"
                )));
            }
        }
        Ok(true)
    }
}

// Kafka's glob syntax supports *, ?, non-nesting {a,b}, and escaping. Invalid
// patterns are literal, and square brackets are literals rather than ranges.
fn glob(component: &str) -> Option<regex::Regex> {
    let mut expression = String::from("^");
    let mut group = false;
    let mut special = false;
    let mut chars = component.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '*' => {
                expression.push_str(".*");
                special = true;
            }
            '?' => {
                expression.push('.');
                special = true;
            }
            '{' => {
                if group {
                    return None;
                }
                group = true;
                special = true;
                expression.push_str("(?:");
            }
            '}' if group => {
                group = false;
                expression.push(')');
            }
            ',' if group => expression.push('|'),
            '\\' => {
                let next = chars.next().unwrap_or('\\');
                expression.push_str(&regex::escape(&next.to_string()));
            }
            _ => expression.push_str(&regex::escape(&ch.to_string())),
        }
    }
    if group || !special {
        return None;
    }
    expression.push('$');
    regex::Regex::new(&expression).ok()
}

const fn shell_whitespace(ch: char) -> bool {
    // JLine DefaultParser calls Java Character.isWhitespace(char), which
    // excludes non-breaking spaces and includes the ASCII file separators.
    matches!(ch, '\u{0009}'..='\u{000d}' | '\u{001c}'..='\u{0020}' | '\u{1680}' |
        '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200a}' | '\u{2028}'..='\u{2029}' |
        '\u{205f}' | '\u{3000}')
}

fn words(line: &str) -> Result<Vec<String>> {
    let mut result = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut active = false;
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' && quote != Some('\'') {
            word.push(
                chars
                    .next()
                    .ok_or_else(|| Error::Usage("unfinished shell escape".into()))?,
            );
            active = true;
        } else if matches!(ch, '\'' | '"') && (quote.is_none() || quote == Some(ch)) {
            quote = if quote.is_none() { Some(ch) } else { None };
            active = true;
        } else if shell_whitespace(ch) && quote.is_none() {
            if active {
                result.push(std::mem::take(&mut word));
                active = false;
            }
        } else {
            word.push(ch);
            active = true;
        }
    }
    if quote.is_some() {
        return Err(Error::Usage("unfinished shell quote".into()));
    }
    if active {
        result.push(word);
    }
    Ok(result)
}

/// Executes native snapshot queries or an interactive command stream.
pub fn execute(args: &MetadataShellArgs) -> Result<()> {
    let prompt = io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && args.node.is_none()
        && args.command.is_empty();
    run_inner(
        args,
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        prompt,
    )
}

/// Runs the shell with explicit I/O, including piped interactive sessions.
pub fn run(args: &MetadataShellArgs, input: &mut impl BufRead, out: &mut impl Write) -> Result<()> {
    run_inner(args, input, out, false)
}

fn run_inner(
    args: &MetadataShellArgs,
    input: &mut impl BufRead,
    out: &mut impl Write,
    prompt: bool,
) -> Result<()> {
    let mut shell = Shell {
        root: load_snapshot(&args.snapshot)?,
        cwd: "/".into(),
        history: VecDeque::new(),
        history_offset: 0,
    };
    if let Some(path) = &args.node {
        shell.command(&["tree".into(), path.clone()], out)?;
    } else if !args.command.is_empty() {
        if args.command[0] == "history" {
            return Err(Error::Usage(
                "history requires an interactive session".into(),
            ));
        }
        shell.command(&args.command, out)?;
    } else {
        if prompt {
            writeln!(out, "[ Kafka Metadata Shell ]")?;
        }
        loop {
            if prompt {
                write!(out, ">> ")?;
                out.flush()?;
            }
            let line = match next_command(&shell, input, out, prompt)? {
                ReadCommand::Line(line) => line,
                ReadCommand::Interrupted => continue,
                ReadCommand::Eof => break,
            };
            shell.remember(&line)?;
            match words(&line).and_then(|words| shell.command(&words, out)) {
                Ok(false) => break,
                Ok(true) => {}
                Err(error) => writeln!(out, "{error}")?,
            }
        }
    }
    out.flush()?;
    Ok(())
}

fn next_command(
    shell: &Shell,
    input: &mut impl BufRead,
    out: &mut impl Write,
    prompt: bool,
) -> Result<ReadCommand> {
    #[cfg(unix)]
    if prompt {
        return terminal::read_line(&shell.history, |line| shell.complete(line), out);
    }
    #[cfg(not(unix))]
    let _ = (shell, out, prompt);
    let mut line = String::new();
    let count = input.take(1024 * 1024 + 1).read_line(&mut line)?;
    if count == 0 {
        return Ok(ReadCommand::Eof);
    }
    if count > 1024 * 1024 {
        return Err(Error::Usage("shell input line exceeds 1 MiB".into()));
    }
    Ok(ReadCommand::Line(line))
}
