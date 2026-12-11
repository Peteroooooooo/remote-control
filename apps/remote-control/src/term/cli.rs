use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Result, anyhow, bail};

use super::{
    client::{connect_session, find, runtime},
    protocol::{
        CHUNK, DATA, DONE, END, ERROR, EXIT, EXIT_TIMEOUT, FLAG_DETACH, FLAG_ELEVATED,
        FLAG_SCRIPT_STDIN, Fields, Frame, INPUT, INPUT_END, MAX_SCRIPT_BYTES, OUTPUT, Open,
        SCRIPT, SCRIPT_END, STDERR, TIMEOUT, What, recv_tree_limited, send_tree_filtered,
        size_text,
    },
};
use crate::{
    i18n::{is_en, tr},
    net, term_proc,
};

pub const EXEC_HELP: &str = "\
Runs a command on a remote device (default: PowerShell 7 if installed, else Windows PowerShell 5.1)
with UTF-8 output. stdout and stderr are streamed separately, and the exit code matches the remote
command (124 on timeout, 255 on local/connection error). Permissions match screen control: My PC
runs immediately, trusted devices prompt once; commands run as the logged-in user by default (pass
--admin to elevate when the remote host runs the background service and allows AI elevation).

Examples:
  remote-control exec laptop \"git status\"
  remote-control exec laptop --shell cmd \"dir /b\"
  remote-control exec laptop --shell wsl \"uname -a\"
  remote-control exec laptop --cwd D:\\proj --timeout 60 \"cargo test\"
  remote-control exec laptop --detach \"cargo build --release\"
  remote-control exec laptop --stdin << 'EOF'
    $x = 'no quoting pain'
    Write-Output $x
  EOF";

pub const CP_HELP: &str = "\
One side is a local path, the other is device:path (a single letter followed by a colon like C:\\… is
treated as a local drive letter). Relative remote paths start from the remote user's home folder,
and ~ refers to that folder. Folders are copied recursively, and existing files are overwritten.
Use --exclude (repeatable) to skip directories/globs like .git, target, node_modules, or *.log.

Examples:
  remote-control cp .\\report.pdf laptop:Desktop
  remote-control cp --exclude .git --exclude target .\\proj laptop:D:\\proj
  remote-control cp --exclude node_modules --max-size 200 laptop:D:\\app .\\app";

/// Options for CLI `remote-control exec`.
#[derive(Clone, Debug)]
pub struct ExecCliOpts {
    pub cwd: Option<String>,
    pub shell: term_proc::ShellKind,
    pub stdin_script: bool,
    pub script_file: Option<PathBuf>,
    /// Timeout in seconds (0 = unlimited).
    pub timeout_secs: u64,
    pub detach: bool,
    pub admin: bool,
    /// Max bytes kept per stream (0 = unlimited).
    pub max_output: usize,
    pub json: bool,
}

impl Default for ExecCliOpts {
    fn default() -> Self {
        Self {
            cwd: None,
            shell: term_proc::ShellKind::Pwsh,
            stdin_script: false,
            script_file: None,
            timeout_secs: 120,
            detach: false,
            admin: false,
            max_output: 0,
            json: false,
        }
    }
}

/// Options for CLI `remote-control cp`.
#[derive(Clone, Debug, Default)]
pub struct CpCliOpts {
    pub excludes: Vec<String>,
    /// Max total size in bytes (0 = unlimited).
    pub max_bytes: u64,
    pub admin: bool,
}

/// Truncates UTF-8 (or arbitrary) output keeping head (40%) and tail (60%) cleanly
/// aligned on UTF-8 char boundaries when `bytes.len() > max_bytes`.
pub fn truncate_output(bytes: &[u8], max_bytes: usize) -> (Vec<u8>, bool) {
    if max_bytes == 0 || bytes.len() <= max_bytes {
        return (bytes.to_vec(), false);
    }
    let head_target = (max_bytes * 2) / 5;
    let tail_target = max_bytes - head_target;
    let mut head_end = head_target.min(bytes.len());
    while head_end > 0 && (bytes[head_end] & 0b1100_0000) == 0b1000_0000 {
        head_end -= 1;
    }
    let mut tail_start = bytes.len().saturating_sub(tail_target);
    while tail_start < bytes.len() && (bytes[tail_start] & 0b1100_0000) == 0b1000_0000 {
        tail_start += 1;
    }
    if tail_start <= head_end {
        return (bytes.to_vec(), false);
    }
    let omitted = tail_start - head_end;
    let marker = format!("\n[... truncated {omitted} bytes ...]\n");
    let mut out = Vec::with_capacity(head_end + marker.len() + (bytes.len() - tail_start));
    out.extend_from_slice(&bytes[..head_end]);
    out.extend_from_slice(marker.as_bytes());
    out.extend_from_slice(&bytes[tail_start..]);
    (out, true)
}

/// `remote-control exec` with default options (kept for backward compatibility).
#[allow(dead_code)]
pub fn exec(device: &str, command: &str, cwd: Option<&str>) -> Result<i32> {
    exec_with_opts(
        device,
        command,
        ExecCliOpts { cwd: cwd.map(str::to_string), ..ExecCliOpts::default() },
    )
}

/// `remote-control exec`: runs one command/script on `device` with full v2 agent options.
pub fn exec_with_opts(device: &str, command: &str, opts: ExecCliOpts) -> Result<i32> {
    use std::io::IsTerminal;
    crate::i18n::init_from_key(&net::default_key_path());

    // Resolve script body from --file, --stdin, or inline command argument.
    let mut script_body: Option<String> = None;
    let mut inline_cmd = command.to_string();
    if let Some(path) = &opts.script_file {
        let s = std::fs::read_to_string(path).map_err(|e| anyhow!("{}: {e}", path.display()))?;
        script_body = Some(s);
        inline_cmd.clear();
    } else if opts.stdin_script {
        let mut s = String::new();
        std::io::stdin().lock().read_to_string(&mut s)?;
        script_body = Some(s);
        inline_cmd.clear();
    } else if inline_cmd.len() > 8_000 {
        // Automatically stream large inline commands to avoid Windows 32KB command-line limits.
        script_body = Some(std::mem::take(&mut inline_cmd));
    }

    if script_body.is_none() && inline_cmd.trim().is_empty() {
        bail!("{}", tr("请提供要执行的命令，或使用 --stdin / --file 传入脚本", "provide a command, or pass a script via --stdin / --file"));
    }

    let mut flags = 0u16;
    if script_body.is_some() {
        flags |= FLAG_SCRIPT_STDIN;
    }
    if opts.detach {
        flags |= FLAG_DETACH;
    }
    if opts.admin {
        flags |= FLAG_ELEVATED;
    }
    let timeout_ms = opts.timeout_secs.saturating_mul(1000).min(u32::MAX as u64) as u32;

    let rt = runtime()?;
    let started = std::time::Instant::now();
    rt.block_on(async {
        let (id, _) = find(device)?;
        let mut open = Open::basic(What::Exec, inline_cmd, opts.cwd.clone().unwrap_or_default());
        open.flags = flags;
        open.shell = opts.shell;
        open.timeout_ms = timeout_ms;
        let requires_v2 = open.requires_v2();

        let mut tr_conn = connect_session(id, open).await?;
        if requires_v2 && !tr_conn.is_v2() {
            tr_conn.close().await;
            bail!(
                "{}",
                tr(
                    "对方的 remote-control 版本较旧，不支持 --stdin / --detach / --shell 等新参数，请更新对方客户端",
                    "Remote peer is running an older remote-control version that does not support --stdin / --detach / --shell; please update the remote peer",
                )
            );
        }

        // Stream script payload if FLAG_SCRIPT_STDIN is set.
        if let Some(script) = script_body {
            let bytes = script.as_bytes();
            if bytes.len() > MAX_SCRIPT_BYTES {
                tr_conn.close().await;
                bail!("script exceeds {} limit", size_text(MAX_SCRIPT_BYTES as u64));
            }
            for chunk in bytes.chunks(CHUNK) {
                tr_conn.write_frame(SCRIPT, chunk).await?;
            }
            tr_conn.write_frame(SCRIPT_END, &[]).await?;
        }

        // Forward piped stdin only when stdin wasn't already consumed as the script body.
        let forward_stdin = !opts.stdin_script && !opts.detach && !std::io::stdin().is_terminal();
        if !forward_stdin {
            tr_conn.write_frame(INPUT_END, &[]).await?;
            tr_conn.finish_send().await;
        } else {
            // Read piped stdin up front in bounded chunks on a helper thread and send before/during execution.
            let mut stdin_buf = Vec::new();
            let _ = std::io::stdin().lock().read_to_end(&mut stdin_buf);
            for chunk in stdin_buf.chunks(CHUNK) {
                tr_conn.write_frame(INPUT, chunk).await?;
            }
            tr_conn.write_frame(INPUT_END, &[]).await?;
            tr_conn.finish_send().await;
        }

        let buffered = opts.json || opts.max_output > 0;
        let mut out_buf: Vec<u8> = Vec::new();
        let mut err_buf: Vec<u8> = Vec::new();
        let mut timed_out = false;

        // Client-side safety-net timeout (host enforces exact timeout_ms; client adds 3s grace).
        let client_deadline = if opts.timeout_secs > 0 && !opts.detach {
            Some(tokio::time::Instant::now() + std::time::Duration::from_secs(opts.timeout_secs + 3))
        } else {
            None
        };

        let code = loop {
            let next_frame = if let Some(dl) = client_deadline {
                match tokio::time::timeout_at(dl, tr_conn.read_frame()).await {
                    Ok(r) => r,
                    Err(_) => {
                        timed_out = true;
                        break EXIT_TIMEOUT;
                    }
                }
            } else {
                tr_conn.read_frame().await
            };
            match next_frame {
                Ok(Some((OUTPUT, b))) => {
                    if buffered {
                        out_buf.extend_from_slice(&b);
                    } else {
                        let mut o = std::io::stdout().lock();
                        o.write_all(&b)?;
                        o.flush()?;
                    }
                }
                Ok(Some((STDERR, b))) => {
                    if buffered {
                        err_buf.extend_from_slice(&b);
                    } else {
                        std::io::stderr().lock().write_all(&b)?;
                    }
                }
                Ok(Some((TIMEOUT, _))) => {
                    timed_out = true;
                }
                Ok(Some((EXIT, b))) => break Fields::new(&b).u32()? as i32,
                Ok(Some(_)) => {}
                _ => bail!(
                    "{}",
                    tr(
                        "连接断开了，命令可能还没跑完",
                        "Connection lost; the command may not have finished",
                    )
                ),
            }
        };

        tr_conn.close().await;

        let (final_out, out_trunc) = if opts.max_output > 0 {
            truncate_output(&out_buf, opts.max_output)
        } else {
            (out_buf, false)
        };
        let (final_err, err_trunc) = if opts.max_output > 0 {
            truncate_output(&err_buf, opts.max_output)
        } else {
            (err_buf, false)
        };

        if opts.json {
            let mut obj = serde_json::json!({
                "exit_code": code,
                "timed_out": timed_out,
                "duration_ms": started.elapsed().as_millis() as u64,
                "stdout": String::from_utf8_lossy(&final_out),
                "stderr": String::from_utf8_lossy(&final_err),
                "truncated": out_trunc || err_trunc,
            });
            if opts.detach {
                let text = String::from_utf8_lossy(&final_out);
                let mut pid: Option<u32> = None;
                let mut log: Option<String> = None;
                for line in text.lines() {
                    if let Some(v) = line.strip_prefix("pid=") {
                        pid = v.trim().parse().ok();
                    } else if let Some(v) = line.strip_prefix("log=") {
                        log = Some(v.trim().to_string());
                    }
                }
                obj["pid"] = serde_json::json!(pid);
                obj["log"] = serde_json::json!(log);
            }
            println!("{}", serde_json::to_string(&obj)?);
        } else {
            if buffered {
                if !final_out.is_empty() {
                    let mut o = std::io::stdout().lock();
                    o.write_all(&final_out)?;
                    o.flush()?;
                }
                if !final_err.is_empty() {
                    std::io::stderr().lock().write_all(&final_err)?;
                }
            }
            if timed_out {
                eprintln!(
                    "{}",
                    if is_en() {
                        format!("remote-control: command timed out after {}s (exit 124)", opts.timeout_secs)
                    } else {
                        format!("remote-control: 命令执行超时（{} 秒），已中止（退出码 124）", opts.timeout_secs)
                    }
                );
            }
        }
        Ok(code)
    })
}

/// `设备:路径` → (device, path); None for a local path (`C:\…` is a drive letter, not a device).
pub(super) fn remote_side(s: &str) -> Option<(&str, &str)> {
    let (d, p) = s.split_once(':')?;
    (d.chars().count() > 1).then_some((d, p))
}

/// `remote-control cp` with default options.
#[allow(dead_code)]
pub fn cp(from: &str, to: &str) -> Result<()> {
    cp_with_opts(from, to, CpCliOpts::default())
}

/// `remote-control cp`: one side is `device:path`. A folder goes with everything in it.
pub fn cp_with_opts(from: &str, to: &str, opts: CpCliOpts) -> Result<()> {
    crate::i18n::init_from_key(&net::default_key_path());
    let (what, device, remote, local) = match (remote_side(from), remote_side(to)) {
        (None, Some((d, p))) => (What::Put, d, p, from),
        (Some((d, p)), None) => (What::Get, d, p, to),
        (Some(_), Some(_)) => bail!(
            "{}",
            tr(
                "两边都是远程路径；一次只能在本机和一台设备之间复制",
                "Both sides are remote paths; copy only works between this computer and one remote device",
            )
        ),
        (None, None) => bail!(
            "{}",
            tr(
                "有一边要写成 设备:路径，例如 laptop:D:\\Desktop\\a.txt",
                "One side must be written as device:path, e.g. laptop:D:\\Desktop\\a.txt",
            )
        ),
    };
    let local = PathBuf::from(local);
    let rt = runtime()?;
    let (files, bytes) = rt.block_on(async {
        let (id, _) = find(device)?;
        let mut open = Open::basic(what, remote.to_string(), String::new());
        if opts.admin {
            open.flags |= FLAG_ELEVATED;
        }
        open.excludes = opts.excludes.clone();
        open.max_bytes = opts.max_bytes;
        let requires_v2 = open.requires_v2();

        let mut tr_conn = connect_session(id, open).await?;
        if requires_v2 && !tr_conn.is_v2() {
            tr_conn.close().await;
            bail!(
                "{}",
                tr(
                    "对方的 remote-control 版本较旧，不支持下载时使用 --exclude / --max-size，请更新对方客户端",
                    "Remote peer is running an older version that does not support --exclude / --max-size on download; please update the remote peer",
                )
            );
        }
        let r = match what {
            What::Put => {
                let (tx, mut rx) = tokio::sync::mpsc::channel::<Frame>(64);
                let excludes = opts.excludes.clone();
                let max_bytes = opts.max_bytes;
                let sender = tokio::task::spawn_blocking(move || send_tree_filtered(&local, &tx, &excludes, max_bytes));
                while let Some((k, p)) = rx.recv().await {
                    tr_conn.write_frame(k, &p).await?;
                }
                sender.await??;
                match tr_conn.read_frame().await {
                    Ok(Some((DONE, b))) => {
                        let mut f = Fields::new(&b);
                        Ok((f.u64()?, f.u64()?))
                    }
                    Ok(Some((ERROR, b))) => Err(anyhow!("{}", String::from_utf8_lossy(&b))),
                    _ => Err(anyhow!(
                        "{}",
                        tr("连接断开了，可能没复制完", "Connection lost; the copy may be incomplete")
                    )),
                }
            }
            _ => {
                let (tx, mut rx) = tokio::sync::mpsc::channel::<Frame>(64);
                let max_bytes = opts.max_bytes;
                let writer = tokio::task::spawn_blocking(move || recv_tree_limited(&local, &mut rx, max_bytes));
                while let Ok(Some(f)) = tr_conn.read_frame().await {
                    let end = matches!(f.0, END | ERROR);
                    if tx.send(f).await.is_err() || end {
                        break;
                    }
                }
                drop(tx);
                writer.await?
            }
        };
        tr_conn.close().await;
        r
    })?;
    if is_en() {
        eprintln!("Copied {files} file(s), {}", size_text(bytes));
    } else {
        eprintln!("已复制 {files} 个文件，共 {}", size_text(bytes));
    }
    Ok(())
}

/// Executes one `GuiReq` on `device` over the pooled `rc/term/1` connection.
fn gui_call(device: &str, req: &crate::agent_gui::GuiReq) -> Result<(serde_json::Value, Vec<u8>)> {
    crate::i18n::init_from_key(&net::default_key_path());
    let payload = serde_json::to_string(req)?;
    let rt = runtime()?;
    rt.block_on(async {
        let (id, _) = find(device)?;
        let open = Open::basic(What::Gui, payload, String::new());
        let mut tr_conn = connect_session(id, open).await?;
        if !tr_conn.is_v2() {
            tr_conn.close().await;
            bail!(
                "{}",
                tr(
                    "对方的 remote-control 版本较旧，不支持 GUI 远控命令（windows/shot/ui），请更新对方客户端",
                    "Remote peer is running an older version without GUI agent commands (windows/shot/ui); please update the remote peer",
                )
            );
        }
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut bin = Vec::new();
        let code = loop {
            match tr_conn.read_frame().await {
                Ok(Some((OUTPUT, b))) => out.extend_from_slice(&b),
                Ok(Some((STDERR, b))) => err.extend_from_slice(&b),
                Ok(Some((DATA, b))) => bin.extend_from_slice(&b),
                Ok(Some((EXIT, b))) => break Fields::new(&b).u32()? as i32,
                Ok(Some(_)) => {}
                _ => bail!("{}", tr("连接断开了", "Connection lost")),
            }
        };
        tr_conn.close().await;
        if code != 0 {
            let msg = String::from_utf8_lossy(&err).trim().to_string();
            bail!("{}", if msg.is_empty() { format!("gui command failed (exit {code})") } else { msg });
        }
        let val: serde_json::Value = serde_json::from_slice(&out).map_err(|e| anyhow!("invalid gui json: {e}"))?;
        Ok((val, bin))
    })
}

/// `remote-control windows <device>`
pub fn windows(device: &str, filter: Option<&str>, wait_secs: f64, json: bool) -> Result<()> {
    let wait_ms = (wait_secs.clamp(0.0, 30.0) * 1000.0) as u32;
    let req = crate::agent_gui::GuiReq::Windows { filter: filter.unwrap_or("").to_string(), wait_ms };
    let (val, _) = gui_call(device, &req)?;
    if json {
        println!("{}", serde_json::to_string(&val)?);
        return Ok(());
    }
    let env = val["env"].as_str().unwrap_or("unknown");
    println!("env: {env}");
    if let Some(mons) = val["monitors"].as_array()
        && !mons.is_empty()
    {
        for m in mons {
            let idx = m["index"].as_u64().unwrap_or(0);
            let w = m["width"].as_u64().unwrap_or(0);
            let h = m["height"].as_u64().unwrap_or(0);
            let x = m["x"].as_i64().unwrap_or(0);
            let y = m["y"].as_i64().unwrap_or(0);
            let tag = if m["is_virtual"].as_bool().unwrap_or(false) {
                format!("virtual#{}", m["slot"].as_u64().unwrap_or(0))
            } else if m["primary"].as_bool().unwrap_or(false) {
                "primary".to_string()
            } else {
                "display".to_string()
            };
            println!("monitor[{idx}] {w}x{h} @({x},{y}) [{tag}]");
        }
    }
    if let Some(wins) = val["windows"].as_array() {
        if wins.is_empty() {
            println!("(no visible windows)");
        } else {
            for w in wins {
                let hwnd = w["hwnd"].as_u64().unwrap_or(0);
                let mon = w["monitor"].as_u64().unwrap_or(0);
                let x = w["x"].as_i64().unwrap_or(0);
                let y = w["y"].as_i64().unwrap_or(0);
                let width = w["width"].as_i64().unwrap_or(0);
                let height = w["height"].as_i64().unwrap_or(0);
                let min = if w["minimized"].as_bool().unwrap_or(false) { " [min]" } else { "" };
                let app = w["app_name"].as_str().unwrap_or("");
                let title = w["title"].as_str().unwrap_or("");
                println!("hwnd={hwnd:<10} m={mon} ({x},{y} {width}x{height}){min} [{app}] {title}");
            }
        }
    }
    Ok(())
}

/// Parses `x,y,w,h` into `[i32; 4]`.
pub fn parse_region(s: &str) -> Result<[i32; 4]> {
    let parts: Vec<i32> = s
        .split(',')
        .map(|p| p.trim().parse::<i32>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| anyhow!("invalid --region `{s}` (expected x,y,w,h)"))?;
    if parts.len() != 4 || parts[2] <= 0 || parts[3] <= 0 {
        bail!("invalid --region `{s}` (expected x,y,w,h with w>0, h>0)");
    }
    Ok([parts[0], parts[1], parts[2], parts[3]])
}

/// `remote-control shot <device>`
#[allow(clippy::too_many_arguments)]
pub fn shot(
    device: &str,
    out_path: Option<PathBuf>,
    hwnd: u64,
    monitor: Option<u8>,
    region: Option<&str>,
    max_width: u32,
    vdisplay: bool,
    format: Option<&str>,
    quality: u8,
    json: bool,
) -> Result<()> {
    let region = match region {
        Some(r) => Some(parse_region(r)?),
        None => None,
    };
    let resolved_fmt = if let Some(f) = format {
        f.to_ascii_lowercase()
    } else if let Some(ext) = out_path.as_ref().and_then(|p| p.extension()).and_then(|e| e.to_str()) {
        if ext.eq_ignore_ascii_case("png") { "png".into() } else { "jpg".into() }
    } else {
        "jpg".into()
    };
    let req = crate::agent_gui::GuiReq::Shot {
        hwnd,
        monitor,
        region,
        max_width,
        vdisplay,
        format: resolved_fmt,
        quality,
    };
    let (mut val, img_bytes) = gui_call(device, &req)?;
    let actual_ext = val["format"].as_str().unwrap_or("jpg").to_string();
    let path = match out_path {
        Some(p) => p,
        None => {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let safe_dev: String = device.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(16).collect();
            std::env::temp_dir().join(format!("rc-shot-{safe_dev}-{ts}.{actual_ext}"))
        }
    };
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&path, &img_bytes).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    val["path"] = serde_json::json!(path.display().to_string());
    if json {
        println!("{}", serde_json::to_string(&val)?);
    } else {
        println!(
            "saved: {} ({} {}x{}, src={}x{}, origin={},{}, {})",
            path.display(),
            actual_ext.to_uppercase(),
            val["width"].as_u64().unwrap_or(0),
            val["height"].as_u64().unwrap_or(0),
            val["src_width"].as_u64().unwrap_or(0),
            val["src_height"].as_u64().unwrap_or(0),
            val["origin_x"].as_i64().unwrap_or(0),
            val["origin_y"].as_i64().unwrap_or(0),
            size_text(img_bytes.len() as u64),
        );
    }
    Ok(())
}

/// `remote-control ui <device> ...`
pub fn ui(device: &str, req: crate::agent_gui::GuiReq, json: bool) -> Result<()> {
    let is_tree = matches!(req, crate::agent_gui::GuiReq::UiTree { .. });
    let (val, _) = gui_call(device, &req)?;
    if json {
        println!("{}", serde_json::to_string(&val)?);
    } else if is_tree {
        print!("{}", crate::agent_gui::format_ui_tree(&val));
    } else {
        println!("{}", serde_json::to_string(&val)?);
    }
    Ok(())
}

/// The skill that teaches Claude Code and Codex the commands; `{exe}` is this program.
const SKILL: &str = r#"---
name: remote-control
description: Run commands on, inspect, fix, and copy files to or from the user's other Windows computers (the devices in the remote-control lobby, e.g. a laptop or a family member's PC). Use when the user asks to do anything on another computer.
---

# Control Another Computer (remote-control)

Executable: `{exe}` (written below as `remote-control`). It reuses the running lobby's persistent connection pool and permissions.

## 1. Discover Devices

```
remote-control devices [--json]
```

Pass the device name (case-insensitive, unique partial match) or device ID as `<device>`.

## 2. Run Commands (`exec`)

```
remote-control exec <device> 'git status'
remote-control exec <device> --cwd 'D:\proj' --shell cmd 'dir /b'
remote-control exec <device> --shell wsl 'uname -a'
remote-control exec <device> --timeout 60 --max-output 32768 'cargo test'
remote-control exec <device> --detach 'cargo build --release'
remote-control exec <device> --stdin << 'EOF'
$files = Get-ChildItem -Name
$files | Select-Object -First 20
EOF
```

- **Zero-escaping scripts**: Whenever a command is multiline, contains `$`, quotes, or exceeds a few lines, ALWAYS use `--stdin` with a single-quoted heredoc (`<< 'EOF'`) or `--file <script>` to avoid shell quoting bugs and Windows command-line limits.
- **Shells**: Default is PowerShell (`pwsh` / 5.1, UTF-8). Use `--shell cmd` for fast simple commands (skips PowerShell startup), or `--shell wsl` to run directly inside remote WSL2.
- **Timeouts & Exit Codes**: Default timeout is 120s (`--timeout 0` for unlimited). Exit `124` = timed out (partial output preserved); `255` = local/connection error; otherwise matches the remote command's exit code.
- **Background Jobs**: Use `--detach` for builds, servers, or long-running tasks. It returns `pid=<PID>` and `log=<path>` immediately without killing the process on disconnect; inspect logs later with a normal `exec`.
- **Token Saving**: Pass `--max-output <bytes>` (e.g. `32768`) on noisy commands to keep head + tail cleanly truncated. Pass `--json` for structured `{exit_code, timed_out, duration_ms, stdout, stderr, truncated}`.
- **Permissions**: Commands run as the logged-in user by default (safe); pass `--admin` only when elevation is genuinely required (service mode + host allows `ai-admin`). My PC devices run immediately even when locked; trusted devices prompt once (60s grace).

## 3. Copy Files (`cp`)

```
remote-control cp .\report.pdf <device>:Desktop
remote-control cp --exclude .git --exclude target --exclude node_modules .\proj <device>:D:\proj
remote-control cp --exclude '*.log' --max-size 200 '<device>:D:\logs' .\logs
```

Specify the remote side as `device:path` (relative paths start from remote user's home). Always pass `--exclude` when copying repositories or project folders to avoid transferring build artifacts.

## 4. GUI & Screen Control (`windows`, `ui`, `shot`)

When interacting with GUI apps (no CLI available) or inspecting visual errors:

```
remote-control windows <device> [--filter Chrome] [--wait 5] [--json]
remote-control ui tree <device> --hwnd <HWND> [--max-depth 6] [--json]
remote-control ui invoke <device> --hwnd <HWND> --name 'Save'
remote-control ui set-value <device> --hwnd <HWND> --auto-id 'txtPath' 'D:\out.txt'
remote-control shot <device> [out.jpg] [--hwnd <HWND> | --monitor 0 | --region x,y,w,h] [--format jpg|png --quality 82] [--vdisplay]
remote-control ui click <device> <x> <y> [--hwnd <HWND>] [--bg] [--double] [--vdisplay]
remote-control ui type <device> 'hello 你好' [--hwnd <HWND>] [--enter] [--raw-keys]
remote-control ui key <device> 'ctrl+s' [--hwnd <HWND>]
remote-control ui scroll <device> <x> <y> -360
remote-control ui focus <device> --hwnd <HWND> [--vdisplay]
```

- **UIA first, screenshot as fallback**: Always run `windows` (with `--wait` after launching an app instead of sleeping) -> `ui tree` first (fast, low-token, exact coordinates & zero-focus `ui invoke` / `ui set-value`). Use `shot` (JPEG by default, ~4× smaller than PNG) only when UIA lacks labels (Electron/Canvas/popups) or to visually verify results, then inspect the saved image with your local image reader. `ui type` automatically uses clipboard paste + restore for long or multiline text (`--raw-keys` forces per-key input).
- **Virtual display isolation (`--vdisplay`)**: Pass `--vdisplay` on `shot` / `ui` when a SudoVDA virtual display exists to move and operate the target window without disturbing the remote user's physical screen.
- **Headless / locked hosts**: `exec` and `cp` work even when locked or headless; `windows` reports `env: locked|headless` cleanly without hanging.

## 5. Efficiency & Safety Rules

- **Batch read-only checks**: Combine related read-only inspections (e.g., git status + branch + last log, or service status + port check) into a single `exec` call to minimize turns.
- **Confirm destructive actions**: Ask the user before deleting data, rebooting, modifying network/proxy settings, or passing `--admin` for system changes.
- **Interactive terminal**: For human interactive use, users can click **Terminal** in the lobby or viewer title bar.
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillState {
    NotInstalled,
    Installed,
    Outdated,
}

fn skill_home() -> Result<PathBuf> {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("{}", tr("找不到用户文件夹", "User home folder not found")))
}

fn skill_dirs(home: &Path) -> [(&'static str, PathBuf); 2] {
    [".claude", ".agents"].map(|dir| (dir, home.join(dir).join("skills").join("remote-control")))
}

fn rendered_skill(exe: &Path) -> String {
    SKILL.replace("{exe}", &exe.display().to_string())
}

pub(super) fn install_skill_in(home: &Path, exe: &Path) -> Result<String> {
    let text = rendered_skill(exe);
    let mut done = Vec::new();
    for (dir, d) in skill_dirs(home) {
        std::fs::create_dir_all(&d).map_err(|e| anyhow!("{}{}{e}", d.display(), tr("：", ": ")))?;
        std::fs::write(d.join("SKILL.md"), &text).map_err(|e| anyhow!("{}{}{e}", d.display(), tr("：", ": ")))?;
        done.push(format!("~\\{dir}\\skills"));
    }
    Ok(done.join(tr(" 和 ", " and ")))
}

/// Writes the skill for Claude Code (`~/.claude/skills`) and Codex (`~/.agents/skills`); where it went.
pub fn install_skill() -> Result<String> {
    let home = skill_home()?;
    let exe = crate::install::live_exe()?;
    install_skill_in(&home, &exe)
}

pub(super) fn skill_state_in(home: &Path, exe: &Path) -> SkillState {
    let expected = rendered_skill(exe);
    let mut any_exists = false;
    let mut all_match = true;
    for (_, d) in skill_dirs(home) {
        let file = d.join("SKILL.md");
        match std::fs::read_to_string(&file) {
            Ok(content) => {
                any_exists = true;
                if content != expected {
                    all_match = false;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                all_match = false;
            }
            Err(_) => {
                if file.exists() {
                    any_exists = true;
                }
                all_match = false;
            }
        }
    }
    if !any_exists {
        SkillState::NotInstalled
    } else if all_match {
        SkillState::Installed
    } else {
        SkillState::Outdated
    }
}

/// Checks whether the remote-control skill is installed for both Claude Code
/// and Codex and matches this executable's path and current template.
pub fn skill_state() -> SkillState {
    let Ok(home) = skill_home() else { return SkillState::NotInstalled };
    let Ok(exe) = crate::install::live_exe() else { return SkillState::NotInstalled };
    skill_state_in(&home, &exe)
}

pub(super) fn uninstall_skill_in(home: &Path) -> Result<()> {
    for (_, d) in skill_dirs(home) {
        match std::fs::remove_file(d.join("SKILL.md")) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(anyhow!("{}{}{e}", d.display(), tr("：", ": "))),
        }
        let _ = std::fs::remove_dir(&d);
    }
    Ok(())
}

/// Removes the installed remote-control skill from Claude Code and Codex.
pub fn uninstall_skill() -> Result<()> {
    let home = skill_home()?;
    uninstall_skill_in(&home)
}
