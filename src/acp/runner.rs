//! ACP v1 stdio proxy process driver, headless runner, and CLI flag parsers.

use std::env;
use std::fs::OpenOptions;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;

use serde_json::{json, Value};

use crate::settings::{
    expand_tilde, read_line_bounded, read_regular_file_bounded, resolve_agy_bin, BoundedLine,
    ACP_PROXY_ENV, AGY_AUTO_COMPACT_OVERRIDE_ENV, MAX_CONFIG_BYTES, MAX_LINE_BYTES,
    UNIX_O_NOFOLLOW, UNIX_O_NONBLOCK,
};

use super::coordinator::{id_key, Outbound, ProxyCoordinator};
use super::{
    AcpProxyConfig, AcpRunConfig, AcpRunReport, ACP_CHANNEL_BOUND, CLIENT_NAME, CLIENT_VERSION,
    DEFAULT_MAX_AUTO_COMPACTS,
};

fn spawn_agy_acp(cfg: &AcpProxyConfig, cwd: Option<&Path>) -> io::Result<Child> {
    let mut cmd = Command::new(&cfg.agy_bin);
    cmd.arg("acp");
    for a in &cfg.agy_args {
        cmd.arg(a);
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.env(ACP_PROXY_ENV, "1");
    if let Some(ref ov) = cfg.native_auto_compact {
        let trimmed = ov.trim();
        if !trimmed.is_empty() {
            cmd.env(AGY_AUTO_COMPACT_OVERRIDE_ENV, trimmed);
        }
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.spawn()
}

fn write_json_line<W: Write>(writer: &mut W, msg: &Value) -> io::Result<()> {
    let line = serde_json::to_string(msg)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    writer.write_all(line.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

pub fn append_proxy_log_line(path: &Path, line: &str) -> io::Result<()> {
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(UNIX_O_NOFOLLOW | UNIX_O_NONBLOCK);
    }
    let mut f = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = f.metadata()?;
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "proxy log path is not a regular file",
            ));
        }
        if (meta.permissions().mode() & 0o777) != 0o600 {
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
    }
    writeln!(f, "{line}")
}

fn append_log(log_file: &Option<PathBuf>, line: &str) {
    if let Some(path) = log_file {
        let _ = append_proxy_log_line(path, line);
    }
}

enum ProxyEvent {
    ClientMsg(Value),
    ClientEof,
    AgentMsg(Value),
    AgentEof,
}

fn spawn_stderr_forwarder(mut reader: std::process::ChildStderr) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut err_out = io::stderr().lock();
            let _ = err_out.write_all(&buf[..n]);
            let _ = err_out.flush();
        }
    })
}

fn pump_jsonrpc_lines<R: Read>(
    reader: R,
    tx: mpsc::SyncSender<ProxyEvent>,
    label: &'static str,
    make_msg: fn(Value) -> ProxyEvent,
    eof_ev: ProxyEvent,
) {
    let mut reader = BufReader::new(reader);
    let mut raw = Vec::with_capacity(4096);
    loop {
        match read_line_bounded(&mut reader, &mut raw, MAX_LINE_BYTES) {
            Ok(BoundedLine::Eof) | Err(_) => break,
            Ok(BoundedLine::Oversized(_)) => {
                eprintln!("[{CLIENT_NAME} acp] dropped oversized {label} JSON-RPC line (>16 MiB)");
                raw.clear();
                raw.shrink_to(4096);
            }
            Ok(BoundedLine::Line(_)) => {
                let Ok(s) = std::str::from_utf8(&raw) else {
                    continue;
                };
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                    if tx.send(make_msg(val)).is_err() {
                        break;
                    }
                }
            }
        }
    }
    let _ = tx.send(eof_ev);
}

/// Run transparent official ACP v1 pure-protocol proxy over stdio.
pub fn run_acp_proxy(cfg: AcpProxyConfig) -> io::Result<i32> {
    let mut child = spawn_agy_acp(&cfg, None)?;
    let mut child_stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("failed to open agy acp stdin"))?;
    let child_stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("failed to open agy acp stdout"))?;
    let child_stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("failed to open agy acp stderr"))?;

    let stderr_handle = spawn_stderr_forwarder(child_stderr);

    let (tx, rx) = mpsc::sync_channel::<ProxyEvent>(ACP_CHANNEL_BOUND);
    let tx_client = tx.clone();
    thread::spawn(move || {
        let stdin = io::stdin();
        pump_jsonrpc_lines(
            stdin.lock(),
            tx_client,
            "client",
            ProxyEvent::ClientMsg,
            ProxyEvent::ClientEof,
        );
    });

    thread::spawn(move || {
        pump_jsonrpc_lines(
            child_stdout,
            tx,
            "agent",
            ProxyEvent::AgentMsg,
            ProxyEvent::AgentEof,
        );
    });

    let mut coord = ProxyCoordinator::new(
        cfg.max_auto_compacts,
        cfg.auto_compact_threshold,
        cfg.threshold_compact_prompt.clone(),
        cfg.quiet_notices,
    );
    let stdout = io::stdout();
    let mut client_out = stdout.lock();
    let mut child_stdin_open = true;

    for ev in rx {
        match ev {
            ProxyEvent::ClientMsg(msg) => {
                append_log(&cfg.log_file, &format!("C->A {msg}"));
                for act in coord.on_client_message(msg) {
                    match act {
                        Outbound::ToAgent(v) => {
                            if child_stdin_open && write_json_line(&mut child_stdin, &v).is_err() {
                                child_stdin_open = false;
                            }
                        }
                        Outbound::ToClient(v) => {
                            let _ = write_json_line(&mut client_out, &v);
                        }
                    }
                }
            }
            ProxyEvent::AgentMsg(msg) => {
                append_log(&cfg.log_file, &format!("A->C {msg}"));
                for act in coord.on_agent_message(msg) {
                    match act {
                        Outbound::ToAgent(v) => {
                            append_log(&cfg.log_file, &format!("PROXY->A {v}"));
                            if child_stdin_open && write_json_line(&mut child_stdin, &v).is_err() {
                                child_stdin_open = false;
                            }
                        }
                        Outbound::ToClient(v) => {
                            let _ = write_json_line(&mut client_out, &v);
                        }
                    }
                }
            }
            ProxyEvent::ClientEof => {
                if child_stdin_open {
                    drop(child_stdin);
                }
                break;
            }
            ProxyEvent::AgentEof => break,
        }
    }

    let status = child.wait()?;
    let _ = stderr_handle.join();
    Ok(status.code().unwrap_or(0))
}

fn pick_permission_option_id(params: &Value, allow: bool) -> Option<String> {
    let options = params.get("options")?.as_array()?;
    let preferred_kinds: &[&str] = if allow {
        &["allow_once", "allow_always", "allow"]
    } else {
        &["reject_once", "reject_always", "deny", "reject"]
    };
    for kind in preferred_kinds {
        for opt in options {
            if opt.get("kind").and_then(Value::as_str) == Some(*kind) {
                if let Some(oid) = opt.get("optionId").and_then(Value::as_str) {
                    return Some(oid.to_string());
                }
            }
        }
    }
    None
}

fn send_client_req<W: Write>(
    coord: &mut ProxyCoordinator,
    stdin_w: &mut W,
    req: Value,
) -> io::Result<()> {
    for a in coord.on_client_message(req) {
        if let Outbound::ToAgent(v) = a {
            write_json_line(stdin_w, &v)?;
        }
    }
    Ok(())
}

/// Standalone headless official ACP v1 pure-protocol runner with autonomous `/compact`.
pub fn run_acp_headless(mut cfg: AcpRunConfig) -> io::Result<AcpRunReport> {
    if cfg.auto_approve
        && !cfg
            .proxy
            .agy_args
            .iter()
            .any(|a| a == "--dangerously-skip-permissions")
    {
        cfg.proxy
            .agy_args
            .push("--dangerously-skip-permissions".to_string());
    }
    let cwd_abs = cfg.cwd.canonicalize().unwrap_or_else(|_| cfg.cwd.clone());
    let mut child = spawn_agy_acp(&cfg.proxy, Some(&cwd_abs))?;
    let mut child_stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("failed to open agy acp stdin"))?;
    let child_stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("failed to open agy acp stdout"))?;
    let child_stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("failed to open agy acp stderr"))?;

    let stderr_handle = spawn_stderr_forwarder(child_stderr);
    let mut reader = BufReader::new(child_stdout);
    let mut next_id: u64 = 1;
    let mut alloc_id = || {
        let cur = next_id;
        next_id += 1;
        cur
    };

    let mut coord = ProxyCoordinator::new(
        cfg.proxy.max_auto_compacts,
        cfg.proxy.auto_compact_threshold,
        cfg.proxy.threshold_compact_prompt.clone(),
        true,
    );

    let mut wait_for_id = |target_id: u64,
                           stdin_w: &mut std::process::ChildStdin,
                           coord: &mut ProxyCoordinator,
                           response_text: &mut String,
                           stream_text: bool|
     -> io::Result<Value> {
        let target_key = id_key(&json!(target_id)).unwrap();
        let mut raw_line = Vec::with_capacity(4096);
        loop {
            match read_line_bounded(&mut reader, &mut raw_line, MAX_LINE_BYTES)? {
                BoundedLine::Eof => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "agy acp closed stdout before replying",
                    ));
                }
                BoundedLine::Oversized(_) => {
                    eprintln!(
                        "[{CLIENT_NAME} acp] dropped oversized agent JSON-RPC line (>16 MiB)"
                    );
                    raw_line.clear();
                    raw_line.shrink_to(4096);
                    continue;
                }
                BoundedLine::Line(_) => {}
            }
            let Ok(line) = std::str::from_utf8(&raw_line) else {
                continue;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            append_log(&cfg.proxy.log_file, &format!("A->R {msg}"));
            for act in coord.on_agent_message(msg) {
                match act {
                    Outbound::ToAgent(v) => {
                        append_log(&cfg.proxy.log_file, &format!("R->A {v}"));
                        eprintln!("[{CLIENT_NAME} acp] autonomous /compact dispatched");
                        write_json_line(stdin_w, &v)?;
                    }
                    Outbound::ToClient(v) => {
                        if v.get("method").and_then(Value::as_str)
                            == Some("session/request_permission")
                        {
                            if let Some(req_id) = v.get("id").cloned() {
                                let opt_id = pick_permission_option_id(
                                    v.get("params").unwrap_or(&Value::Null),
                                    cfg.auto_approve,
                                );
                                let outcome = match opt_id {
                                    Some(oid) => json!({ "outcome": "selected", "optionId": oid }),
                                    None => json!({ "outcome": "cancelled" }),
                                };
                                write_json_line(
                                    stdin_w,
                                    &json!({ "jsonrpc": "2.0", "id": req_id, "result": { "outcome": outcome } }),
                                )?;
                            }
                            continue;
                        }
                        if v.get("method").and_then(Value::as_str) == Some("session/update") {
                            if let Some(upd) = v.get("params").and_then(|p| p.get("update")) {
                                if upd.get("sessionUpdate").and_then(Value::as_str)
                                    == Some("agent_message_chunk")
                                {
                                    if let Some(txt) = upd
                                        .get("content")
                                        .and_then(|c| c.get("text"))
                                        .and_then(Value::as_str)
                                    {
                                        response_text.push_str(txt);
                                        if stream_text {
                                            print!("{txt}");
                                            let _ = io::stdout().flush();
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                        if v.get("id").and_then(id_key).as_deref() == Some(target_key.as_str()) {
                            return Ok(v);
                        }
                    }
                }
            }
        }
    };

    let mut scratch = String::new();

    // 1. initialize
    let init_id = alloc_id();
    send_client_req(
        &mut coord,
        &mut child_stdin,
        json!({
            "jsonrpc": "2.0",
            "id": init_id,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {},
                "clientInfo": { "name": CLIENT_NAME, "version": CLIENT_VERSION }
            }
        }),
    )?;
    let init_res = wait_for_id(init_id, &mut child_stdin, &mut coord, &mut scratch, false)?;
    if let Some(err) = init_res.get("error") {
        return Err(io::Error::other(format!("ACP initialize failed: {err}")));
    }

    // 2. session/new or session/resume
    let sess_req_id = alloc_id();
    let (sess_method, sess_params) = if let Some(ref existing_sid) = cfg.session_id {
        (
            "session/resume",
            json!({
                "sessionId": existing_sid,
                "cwd": cwd_abs.to_string_lossy(),
                "mcpServers": cfg.extra_mcp_servers
            }),
        )
    } else {
        (
            "session/new",
            json!({
                "cwd": cwd_abs.to_string_lossy(),
                "mcpServers": cfg.extra_mcp_servers
            }),
        )
    };
    send_client_req(
        &mut coord,
        &mut child_stdin,
        json!({ "jsonrpc": "2.0", "id": sess_req_id, "method": sess_method, "params": sess_params }),
    )?;
    let sess_res = wait_for_id(
        sess_req_id,
        &mut child_stdin,
        &mut coord,
        &mut scratch,
        false,
    )?;
    if let Some(err) = sess_res.get("error") {
        return Err(io::Error::other(format!("ACP session open failed: {err}")));
    }
    let session_id = sess_res
        .get("result")
        .and_then(|r| r.get("sessionId"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| cfg.session_id.clone())
        .ok_or_else(|| io::Error::other("ACP server did not return sessionId"))?;

    // Optional model / mode selection via official ACP methods.
    for (method, field, val) in [
        ("session/set_model", "modelId", cfg.model.as_deref()),
        ("session/set_mode", "modeId", cfg.mode.as_deref()),
    ] {
        if let Some(v) = val {
            let mid = alloc_id();
            send_client_req(
                &mut coord,
                &mut child_stdin,
                json!({
                    "jsonrpc": "2.0",
                    "id": mid,
                    "method": method,
                    "params": { "sessionId": session_id, field: v }
                }),
            )?;
            let _ = wait_for_id(mid, &mut child_stdin, &mut coord, &mut scratch, false);
        }
    }

    // 3. session/prompt (ProxyCoordinator automatically intercepts and runs /compact if triggered!)
    let mut response_text = String::new();
    let prompt_id = alloc_id();
    send_client_req(
        &mut coord,
        &mut child_stdin,
        json!({
            "jsonrpc": "2.0",
            "id": prompt_id,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": [{ "type": "text", "text": cfg.prompt }]
            }
        }),
    )?;
    let prompt_res = wait_for_id(
        prompt_id,
        &mut child_stdin,
        &mut coord,
        &mut response_text,
        !cfg.json_output,
    )?;
    if !cfg.json_output && !response_text.ends_with('\n') && !response_text.is_empty() {
        println!();
    }

    drop(child_stdin);
    let _ = child.wait();
    let _ = stderr_handle.join();

    if let Some(err) = prompt_res.get("error") {
        return Err(io::Error::other(format!(
            "ACP session/prompt failed: {err}"
        )));
    }
    let result = prompt_res.get("result").cloned().unwrap_or(Value::Null);
    let stop_reason = result
        .get("stopReason")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let usage = result.get("usage").cloned().unwrap_or(Value::Null);
    let st = coord.session_state(&session_id);
    Ok(AcpRunReport {
        session_id,
        stop_reason,
        response: response_text,
        auto_compacts: st.map(|s| s.total_auto_compacts).unwrap_or(0),
        final_used_tokens: st.map(|s| s.last_used_tokens).unwrap_or(0),
        context_size: st.map(|s| s.context_size).unwrap_or(0),
        usage,
    })
}

struct CommonProxyFlags {
    agy_bin: Option<String>,
    max_auto_compacts: usize,
    auto_compact_threshold: u64,
    threshold_prompt: String,
    native_auto_compact: Option<String>,
    quiet_notices: bool,
    log_file: Option<PathBuf>,
    agy_args: Vec<String>,
}

impl CommonProxyFlags {
    fn new(quiet_notices: bool) -> Self {
        Self {
            agy_bin: None,
            max_auto_compacts: DEFAULT_MAX_AUTO_COMPACTS,
            auto_compact_threshold: 0,
            threshold_prompt: "/compact".to_string(),
            native_auto_compact: None,
            quiet_notices,
            log_file: None,
            agy_args: Vec::new(),
        }
    }

    /// Consumes a shared flag at `args[i]`, returning how many args were consumed (0 if unknown).
    fn try_consume(&mut self, args: &[String], i: usize) -> usize {
        let a = args[i].as_str();
        if let Some(val) = a.strip_prefix("--native-auto-compact=") {
            if !val.trim().is_empty() {
                self.native_auto_compact = Some(val.trim().to_string());
            }
            return 1;
        }
        if a.starts_with("--data-root=")
            || a.starts_with("--data-dir=")
            || a.starts_with("--data_dir=")
            || a.starts_with("--grants-path=")
        {
            return 1;
        }
        match a {
            "--agy-bin" if i + 1 < args.len() => {
                self.agy_bin = Some(args[i + 1].clone());
                2
            }
            "--data-root" | "--data-dir" | "--data_dir" | "--grants-path" if i + 1 < args.len() => {
                2
            }
            "--native-auto-compact" if i + 1 < args.len() => {
                let v = args[i + 1].trim();
                if !v.is_empty() {
                    self.native_auto_compact = Some(v.to_string());
                }
                2
            }
            "--max-auto-compacts" if i + 1 < args.len() => {
                self.max_auto_compacts = args[i + 1].parse().unwrap_or(DEFAULT_MAX_AUTO_COMPACTS);
                2
            }
            "--auto-compact-threshold" if i + 1 < args.len() => {
                self.auto_compact_threshold = args[i + 1].parse().unwrap_or(0);
                2
            }
            "--threshold-compact-prompt" if i + 1 < args.len() => {
                self.threshold_prompt = args[i + 1].clone();
                2
            }
            "--proxy-log" if i + 1 < args.len() => {
                self.log_file = Some(PathBuf::from(expand_tilde(&args[i + 1])));
                2
            }
            _ => 0,
        }
    }

    fn into_proxy_config(self) -> AcpProxyConfig {
        AcpProxyConfig {
            agy_bin: resolve_agy_bin(self.agy_bin.as_deref()),
            agy_args: self.agy_args,
            max_auto_compacts: self.max_auto_compacts,
            auto_compact_threshold: self.auto_compact_threshold,
            threshold_compact_prompt: self.threshold_prompt,
            native_auto_compact: self.native_auto_compact,
            quiet_notices: self.quiet_notices,
            log_file: self.log_file,
        }
    }
}

pub fn parse_and_run_acp_proxy(args: &[String]) -> io::Result<i32> {
    let mut common = CommonProxyFlags::new(false);
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            common.agy_args.extend_from_slice(&args[i + 1..]);
            break;
        }
        let step = common.try_consume(args, i);
        if step > 0 {
            i += step;
            continue;
        }
        match a {
            "--quiet-notices" => {
                common.quiet_notices = true;
                i += 1;
            }
            "-h" | "--help" => {
                eprintln!(
                    "Usage: context-radar-mcp acp-proxy [options] [-- <agy acp flags...>]\n\
Options:\n  \
--agy-bin <path>                    Path to agy binary (default: auto-detect)\n  \
--native-auto-compact <val>         Set AGY_CLI_AUTO_COMPACT_OVERRIDE (e.g. 300K, 80%)\n  \
--max-auto-compacts <n>             Max autonomous /compact injections per turn (default: 2)\n  \
--auto-compact-threshold <tokens>   Optional token threshold fallback (default: 0 = off)\n  \
--threshold-compact-prompt <text>   Prompt for threshold compaction (default: /compact)\n  \
--quiet-notices                     Omit inline [Context Radar] status chunk\n  \
--proxy-log <path>                  Append JSON-RPC debug log to file"
                );
                return Ok(0);
            }
            _ => {
                common.agy_args.push(args[i].clone());
                i += 1;
            }
        }
    }
    run_acp_proxy(common.into_proxy_config())
}

fn read_prompt_from_stdin() -> io::Result<String> {
    let mut out = String::new();
    io::stdin()
        .take((MAX_CONFIG_BYTES + 1) as u64)
        .read_to_string(&mut out)?;
    if out.len() > MAX_CONFIG_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "prompt from stdin exceeds 4 MiB limit",
        ));
    }
    Ok(out)
}

pub fn parse_and_run_acp_headless(args: &[String]) -> io::Result<i32> {
    let mut common = CommonProxyFlags::new(true);
    let mut cwd: Option<PathBuf> = None;
    let mut prompt_arg: Option<String> = None;
    let mut prompt_file: Option<String> = None;
    let mut session_id: Option<String> = None;
    let mut model: Option<String> = None;
    let mut mode: Option<String> = None;
    let mut auto_approve = false;
    let mut json_output = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            common.agy_args.extend_from_slice(&args[i + 1..]);
            break;
        }
        if let Some(val) = a.strip_prefix("--prompt-file=") {
            prompt_file = Some(val.to_string());
            i += 1;
            continue;
        }
        let step = common.try_consume(args, i);
        if step > 0 {
            i += step;
            continue;
        }
        match a {
            "-p" | "--prompt" if i + 1 < args.len() => {
                prompt_arg = Some(args[i + 1].clone());
                i += 2;
            }
            "--prompt-file" if i + 1 < args.len() => {
                prompt_file = Some(args[i + 1].clone());
                i += 2;
            }
            "--cwd" if i + 1 < args.len() => {
                cwd = Some(PathBuf::from(expand_tilde(&args[i + 1])));
                i += 2;
            }
            "--session-id" | "--conversation" if i + 1 < args.len() => {
                session_id = Some(args[i + 1].clone());
                i += 2;
            }
            "--model" if i + 1 < args.len() => {
                model = Some(args[i + 1].clone());
                i += 2;
            }
            "--mode" if i + 1 < args.len() => {
                mode = Some(args[i + 1].clone());
                i += 2;
            }
            "--auto-approve" => {
                auto_approve = true;
                i += 1;
            }
            "--json" => {
                json_output = true;
                i += 1;
            }
            "-h" | "--help" => {
                eprintln!(
                    "Usage: context-radar-mcp acp-run (--prompt <text|-> | --prompt-file <path|->) [options] [-- <agy acp flags...>]\n\
Options:\n  \
-p, --prompt <text|->               Prompt to send over official ACP v1 ('-' reads stdin)\n  \
--prompt-file <path|->              Read prompt from regular file or '-' for stdin (avoids argv exposure)\n  \
--cwd <dir>                         Workspace directory (default: current dir)\n  \
--session-id <id>                   Resume an existing ACP session via session/resume\n  \
--model <slug>                      Optional model ID via session/set_model\n  \
--mode <id>                         Optional mode ID via session/set_mode\n  \
--auto-approve                      Auto-approve tool permission requests\n  \
--json                              Emit structured JSON report to stdout\n  \
--agy-bin <path>                    Path to agy binary (default: auto-detect)\n  \
--native-auto-compact <val>         Set AGY_CLI_AUTO_COMPACT_OVERRIDE (e.g. 300K, 80%)\n  \
--max-auto-compacts <n>             Max autonomous /compact rounds (default: 2)\n  \
--auto-compact-threshold <tokens>   Optional token threshold fallback (default: 0 = off)\n  \
--proxy-log <path>                  Append JSON-RPC debug log to file"
                );
                return Ok(0);
            }
            _ => {
                common.agy_args.push(args[i].clone());
                i += 1;
            }
        }
    }

    let prompt = match (prompt_arg, prompt_file) {
        (Some(_), Some(_)) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "specify only one of --prompt or --prompt-file",
            ));
        }
        (Some(p), None) => {
            if p == "-" {
                read_prompt_from_stdin()?
            } else {
                p
            }
        }
        (None, Some(pf)) => {
            if pf == "-" {
                read_prompt_from_stdin()?
            } else {
                read_regular_file_bounded(&PathBuf::from(expand_tilde(&pf)), MAX_CONFIG_BYTES)?
            }
        }
        (None, None) => String::new(),
    };

    if prompt.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "acp-run requires --prompt <text|-> or --prompt-file <path|->",
        ));
    }

    let resolved_cwd =
        cwd.unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let run_cfg = AcpRunConfig {
        proxy: common.into_proxy_config(),
        cwd: resolved_cwd,
        prompt,
        session_id,
        model,
        mode,
        auto_approve,
        json_output,
        extra_mcp_servers: Vec::new(),
    };

    let report = run_acp_headless(run_cfg)?;
    if json_output {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    }
    Ok(0)
}
