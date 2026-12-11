//! macOS: no virtual display driver to install.

#![allow(dead_code)]

use anyhow::{Result, bail};

pub fn is_elevated() -> bool {
    unsafe { libc::geteuid() == 0 }
}

pub fn driver_installed() -> bool {
    false
}

pub fn install_driver() -> Result<()> {
    bail!("virtual displays are not supported on macOS yet")
}

pub fn uninstall_driver() -> Result<()> {
    Ok(())
}
