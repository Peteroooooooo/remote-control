//! OpenSSH configuration for the rcY WSL proxy.
use anyhow::{Result, ensure};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn format_ssh_config(device: &str, path: &str) -> Result<String> {
    ensure!(
        !device.is_empty()
            && device.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
            && !device.starts_with('-'),
        "use a device ID or a simple alias"
    );
    // OpenSSH expands percent tokens before passing ProxyCommand to the
    // platform shell. Keep the executable a single double-quoted argument.
    ensure!(!path.contains(['\r', '\n', '\0']), "invalid SSH proxy path");
    let mut quoted = String::new();
    for ch in path.chars() {
        if ch == '%' {
            quoted.push('%');
        } else if ch == '"' || (cfg!(unix) && matches!(ch, '$' | '`' | '\\')) {
            quoted.push('\\');
        }
        quoted.push(ch);
    }
    Ok(format!(
        r#"# Client: ~/.ssh/config
Host rcy-{device}
    HostName rcy-{device}
    ProxyCommand "{quoted}" wsl-proxy {device}
    StrictHostKeyChecking ask

# Windows: %UserProfile%\.wslconfig
# [wsl2]
# localhostForwarding=true
# vmIdleTimeout=60000

# WSL: /etc/ssh/sshd_config
# Port 2223
# ListenAddress 127.0.0.1
# PasswordAuthentication no
# PermitRootLogin no
# Ubuntu 24.04: prevent ssh.socket from overriding the configured port:
# sudo systemctl disable --now ssh.socket
# sudo systemctl enable --now ssh.service && sudo systemctl restart ssh.service"#
    ))
}

#[test]
fn accepts_a_single_device_and_quotes_the_proxy_path() {
    assert!(
        format_ssh_config("pc-1", "/Applications/Remote Control/rc%")
            .unwrap()
            .contains("rc%%")
    );
    for invalid in ["-v", "a\nb", "pc 2", "$(id)", ""] {
        assert!(format_ssh_config(invalid, "/bin/rc").is_err());
    }
}
