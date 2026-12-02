//! SudoVDA virtual display driver package, silent install, uninstall and probe.
//!
//! Embeds the 4 signed SudoVDA driver files (~90 KB total) directly into the exe
//! so headless/offline Windows hosts can install the driver with zero external
//! downloads or helper binaries (`nefconc.exe` is not needed).

use std::{
    ffi::c_void,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use windows::{
    Win32::{
        Devices::DeviceAndDriverInstallation::{
            DICD_GENERATE_ID, DIF_REGISTERDEVICE, DIF_REMOVE, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
            HDEVINFO, INSTALLFLAG_FORCE, SETUP_DI_GET_CLASS_DEVS_FLAGS, SP_DEVICE_INTERFACE_DATA,
            SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA, SPDRP_HARDWAREID,
            SetupDiCallClassInstaller, SetupDiCreateDeviceInfoList, SetupDiCreateDeviceInfoW,
            SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiEnumDeviceInterfaces,
            SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW, SetupDiGetDeviceRegistryPropertyW,
            SetupDiSetDeviceRegistryPropertyW, SetupUninstallOEMInfW,
        },
        Foundation::{CloseHandle, FreeLibrary, GENERIC_READ, GENERIC_WRITE, HANDLE, HWND},
        Security::Cryptography::{
            CERT_FIND_SHA1_HASH, CERT_OPEN_STORE_FLAGS, CERT_QUERY_ENCODING_TYPE,
            CERT_STORE_ADD_REPLACE_EXISTING, CERT_STORE_OPEN_EXISTING_FLAG,
            CERT_STORE_PROV_SYSTEM_W, CERT_SYSTEM_STORE_LOCAL_MACHINE_ID,
            CERT_SYSTEM_STORE_LOCATION_SHIFT, CRYPT_INTEGER_BLOB, CertAddEncodedCertificateToStore,
            CertCloseStore, CertDeleteCertificateFromStore, CertFindCertificateInStore,
            CertOpenStore, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        },
        System::{
            IO::DeviceIoControl,
            LibraryLoader::{GetProcAddress, LoadLibraryW},
        },
    },
    core::{BOOL, GUID, HSTRING, PCWSTR, s, w},
};

use crate::log;

const SUDOVDA_DLL: &[u8] = include_bytes!("../assets/sudovda/SudoVDA.dll");
const SUDOVDA_INF: &[u8] = include_bytes!("../assets/sudovda/SudoVDA.inf");
const SUDOVDA_CAT: &[u8] = include_bytes!("../assets/sudovda/sudovda.cat");
const SUDOVDA_CER: &[u8] = include_bytes!("../assets/sudovda/sudovda.cer");

/// Hardware ID of the root-enumerated SudoVDA virtual display adapter.
pub const SUDOVDA_HWID: &str = r"root\sudomaker\sudovda";

/// Display device setup class GUID (`{4D36E968-E325-11CE-BFC1-08002BE10318}`).
const GUID_DEVCLASS_DISPLAY: GUID = GUID::from_values(
    0x4D36_E968,
    0xE325,
    0x11CE,
    [0xBF, 0xC1, 0x08, 0x00, 0x2B, 0xE1, 0x03, 0x18],
);

/// SudoVDA control interface GUID (`{E5BCC234-1E0C-418A-A0D4-EF8B7501414D}`).
pub const GUID_SUDOVDA: GUID = GUID::from_values(
    0xE5BC_C234,
    0x1E0C,
    0x418A,
    [0xA0, 0xD4, 0xEF, 0x8B, 0x75, 0x01, 0x41, 0x4D],
);

/// SHA-1 thumbprint of the embedded `sudovda.cer` (`CN=sudovda@su.mk`).
const SUDOVDA_CERT_SHA1: [u8; 20] = [
    0x3C, 0x91, 0x8F, 0xC7, 0x35, 0x25, 0xAD, 0x8B, 0x15, 0x21, 0xB6, 0xDB, 0x26, 0xB7, 0x1F, 0x69,
    0x42, 0x77, 0xCC, 0x49,
];

const IOCTL_SUDO_VERSION: u32 = (0x22 << 16) | (0x8FF << 2);
const SUOI_FORCEDELETE: u32 = 0x0001;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SudoVersion {
    pub major: u8,
    pub minor: u8,
    pub incremental: u8,
    pub test_build: u8,
}

pub(crate) struct OwnedHandle(pub(crate) HANDLE);
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct DevInfoList(HDEVINFO);

impl Drop for DevInfoList {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Returns `true` when the current process runs as Administrator or SYSTEM.
pub fn is_elevated() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() }
}

/// Opens a read/write handle to the active SudoVDA control interface.
pub(crate) fn open_sudovda_device() -> Result<OwnedHandle> {
    unsafe {
        let dev_info = SetupDiGetClassDevsW(
            Some(&GUID_SUDOVDA),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
        .context("SetupDiGetClassDevsW(GUID_SUDOVDA)")?;
        let _guard = DevInfoList(dev_info);

        let mut iface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        if SetupDiEnumDeviceInterfaces(dev_info, None, &GUID_SUDOVDA, 0, &mut iface).is_err() {
            bail!("SudoVDA device interface not present");
        }

        let mut required: u32 = 0;
        let _ = SetupDiGetDeviceInterfaceDetailW(dev_info, &iface, None, 0, Some(&mut required), None);
        if required == 0 {
            bail!("SetupDiGetDeviceInterfaceDetailW returned zero size");
        }

        let mut buf = vec![0u8; required as usize];
        let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        SetupDiGetDeviceInterfaceDetailW(dev_info, &iface, Some(detail), required, None, None)
            .context("SetupDiGetDeviceInterfaceDetailW")?;

        let path_ptr = &(*detail).DevicePath as *const u16;
        let handle = CreateFileW(
            PCWSTR(path_ptr),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .context("CreateFileW(SudoVDA)")?;
        Ok(OwnedHandle(handle))
    }
}

/// Probes the installed SudoVDA driver protocol version, or `None` if unavailable.
pub fn driver_version() -> Option<SudoVersion> {
    let dev = open_sudovda_device().ok()?;
    let mut out = SudoVersion::default();
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            dev.0,
            IOCTL_SUDO_VERSION,
            None,
            0,
            Some(&mut out as *mut _ as *mut c_void),
            size_of::<SudoVersion>() as u32,
            Some(&mut returned),
            None,
        )
        .is_ok()
    };
    ok.then_some(out)
}

/// Returns `true` if SudoVDA is installed and answering protocol queries.
pub fn driver_installed() -> bool {
    driver_version().is_some()
}

/// Silently installs the embedded SudoVDA driver using pure Win32 APIs.
///
/// Idempotent: if SudoVDA is already installed and responding (e.g. from Apollo),
/// returns `Ok(())` immediately without modifying it.
pub fn install_driver() -> Result<()> {
    if let Some(ver) = driver_version() {
        log!(
            "vdisplay-driver: SudoVDA already active ({}.{}.{}.{})",
            ver.major,
            ver.minor,
            ver.incremental,
            ver.test_build
        );
        return Ok(());
    }
    if !is_elevated() {
        bail!("安装虚拟屏驱动需要管理员权限（请用管理员身份运行，或先安装后台服务）");
    }

    static SEQ: AtomicU64 = AtomicU64::new(0);
    let temp_dir = std::env::temp_dir().join(format!(
        "rc-sudovda-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&temp_dir)
        .with_context(|| format!("create temp dir {}", temp_dir.display()))?;
    let _cleanup = TempDirGuard(temp_dir.clone());

    std::fs::write(temp_dir.join("SudoVDA.dll"), SUDOVDA_DLL).context("write SudoVDA.dll")?;
    std::fs::write(temp_dir.join("SudoVDA.inf"), SUDOVDA_INF).context("write SudoVDA.inf")?;
    std::fs::write(temp_dir.join("sudovda.cat"), SUDOVDA_CAT).context("write sudovda.cat")?;
    std::fs::write(temp_dir.join("sudovda.cer"), SUDOVDA_CER).context("write sudovda.cer")?;

    log!("vdisplay-driver: importing certificate into LocalMachine Root & TrustedPublisher");
    import_cert_to_store("Root", SUDOVDA_CER).context("import cert to LocalMachine\\Root")?;
    import_cert_to_store("TrustedPublisher", SUDOVDA_CER)
        .context("import cert to LocalMachine\\TrustedPublisher")?;

    if !has_sudovda_devnode() {
        log!("vdisplay-driver: creating root-enumerated device node {SUDOVDA_HWID}");
        create_root_devnode()?;
    } else {
        log!("vdisplay-driver: reusing existing device node {SUDOVDA_HWID}");
    }

    let inf_path = temp_dir.join("SudoVDA.inf");
    log!("vdisplay-driver: installing driver from {}", inf_path.display());
    update_driver_for_pnp(&inf_path)?;

    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        if let Some(ver) = driver_version() {
            log!(
                "vdisplay-driver: SudoVDA installed and ready ({}.{}.{}.{})",
                ver.major,
                ver.minor,
                ver.incremental,
                ver.test_build
            );
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    bail!("驱动已注册但虚拟屏接口未就绪，请检查设备管理器中的 SudoVDA 设备状态")
}

/// Uninstalls the SudoVDA device node, OEM driver package and certificate.
///
/// Callers must close all active virtual displays before calling this.
pub fn uninstall_driver() -> Result<()> {
    if !is_elevated() {
        bail!("卸载虚拟屏驱动需要管理员权限（请用管理员身份运行，或通过后台服务卸载）");
    }

    let removed_nodes = remove_sudovda_devnodes()?;
    log!("vdisplay-driver: removed {removed_nodes} device node(s)");

    let removed_infs = uninstall_sudovda_oem_infs();
    log!("vdisplay-driver: removed {removed_infs} OEM driver package(s)");

    let _ = delete_cert_from_store("TrustedPublisher", &SUDOVDA_CERT_SHA1);
    let _ = delete_cert_from_store("Root", &SUDOVDA_CERT_SHA1);

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if !driver_installed() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    if driver_installed() {
        bail!("虚拟屏驱动接口仍在运行，可能被其他程序占用，请关闭后重试");
    }
    log!("vdisplay-driver: SudoVDA uninstalled");
    Ok(())
}

fn open_lm_cert_store(store_name: &str) -> Result<windows::Win32::Security::Cryptography::HCERTSTORE> {
    let wname = HSTRING::from(store_name);
    let flags = CERT_OPEN_STORE_FLAGS(
        (CERT_SYSTEM_STORE_LOCAL_MACHINE_ID << CERT_SYSTEM_STORE_LOCATION_SHIFT)
            | CERT_STORE_OPEN_EXISTING_FLAG.0,
    );
    unsafe {
        CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            CERT_QUERY_ENCODING_TYPE(0),
            None,
            flags,
            Some(wname.as_ptr() as *const c_void),
        )
        .with_context(|| format!("CertOpenStore(LocalMachine\\{store_name})"))
    }
}

fn import_cert_to_store(store_name: &str, cert_der: &[u8]) -> Result<()> {
    let store = open_lm_cert_store(store_name)?;
    let res = unsafe {
        CertAddEncodedCertificateToStore(
            Some(store),
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            cert_der,
            CERT_STORE_ADD_REPLACE_EXISTING,
            None,
        )
    };
    unsafe {
        let _ = CertCloseStore(Some(store), 0);
    }
    res.with_context(|| format!("CertAddEncodedCertificateToStore({store_name})"))
}

fn delete_cert_from_store(store_name: &str, sha1: &[u8; 20]) -> Result<usize> {
    let store = open_lm_cert_store(store_name)?;
    let mut sha1_buf = *sha1;
    let blob = CRYPT_INTEGER_BLOB {
        cbData: sha1_buf.len() as u32,
        pbData: sha1_buf.as_mut_ptr(),
    };
    let mut deleted = 0usize;
    unsafe {
        loop {
            let ctx = CertFindCertificateInStore(
                store,
                X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
                0,
                CERT_FIND_SHA1_HASH,
                Some(&blob as *const _ as *const c_void),
                None,
            );
            if ctx.is_null() {
                break;
            }
            // CertDeleteCertificateFromStore always frees `ctx`.
            if CertDeleteCertificateFromStore(ctx).is_ok() {
                deleted += 1;
            } else {
                break;
            }
        }
        let _ = CertCloseStore(Some(store), 0);
    }
    Ok(deleted)
}

fn read_device_hwids(dev_info: HDEVINFO, dev_data: &SP_DEVINFO_DATA) -> Vec<String> {
    let mut required = 0u32;
    unsafe {
        let _ = SetupDiGetDeviceRegistryPropertyW(
            dev_info,
            dev_data,
            SPDRP_HARDWAREID,
            None,
            None,
            Some(&mut required),
        );
    }
    if required < 2 {
        return Vec::new();
    }
    let mut buf = vec![0u8; required as usize];
    let ok = unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            dev_info,
            dev_data,
            SPDRP_HARDWAREID,
            None,
            Some(&mut buf),
            None,
        )
        .is_ok()
    };
    if !ok {
        return Vec::new();
    }
    let words: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    words
        .split(|&w| w == 0)
        .filter(|slice| !slice.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

fn has_sudovda_devnode() -> bool {
    unsafe {
        let Ok(dev_info) = SetupDiGetClassDevsW(
            Some(&GUID_DEVCLASS_DISPLAY),
            PCWSTR::null(),
            None,
            SETUP_DI_GET_CLASS_DEVS_FLAGS(0),
        ) else {
            return false;
        };
        let _guard = DevInfoList(dev_info);
        let mut idx = 0u32;
        loop {
            let mut dev_data = SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInfo(dev_info, idx, &mut dev_data).is_err() {
                break;
            }
            if read_device_hwids(dev_info, &dev_data)
                .iter()
                .any(|h| h.eq_ignore_ascii_case(SUDOVDA_HWID))
            {
                return true;
            }
            idx += 1;
        }
        false
    }
}

fn create_root_devnode() -> Result<()> {
    unsafe {
        let dev_info = SetupDiCreateDeviceInfoList(Some(&GUID_DEVCLASS_DISPLAY), None)
            .context("SetupDiCreateDeviceInfoList")?;
        let _guard = DevInfoList(dev_info);

        let mut dev_data = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        SetupDiCreateDeviceInfoW(
            dev_info,
            w!("Display"),
            &GUID_DEVCLASS_DISPLAY,
            PCWSTR::null(),
            None,
            DICD_GENERATE_ID,
            Some(&mut dev_data),
        )
        .context("SetupDiCreateDeviceInfoW")?;

        // REG_MULTI_SZ: hardware id followed by two NUL UTF-16 code units.
        let hwid_u16: Vec<u16> = SUDOVDA_HWID.encode_utf16().chain([0, 0]).collect();
        let hwid_bytes: Vec<u8> = hwid_u16.iter().flat_map(|w| w.to_le_bytes()).collect();
        SetupDiSetDeviceRegistryPropertyW(
            dev_info,
            &mut dev_data,
            SPDRP_HARDWAREID,
            Some(&hwid_bytes),
        )
        .context("SetupDiSetDeviceRegistryPropertyW(SPDRP_HARDWAREID)")?;

        SetupDiCallClassInstaller(DIF_REGISTERDEVICE, dev_info, Some(&dev_data))
            .context("SetupDiCallClassInstaller(DIF_REGISTERDEVICE)")?;
        Ok(())
    }
}

fn update_driver_for_pnp(inf_path: &Path) -> Result<()> {
    type UpdateFn = unsafe extern "system" fn(
        HWND,
        PCWSTR,
        PCWSTR,
        u32,
        *mut BOOL,
    ) -> BOOL;

    let hwid_w = HSTRING::from(SUDOVDA_HWID);
    let inf_w = HSTRING::from(inf_path.as_os_str());
    unsafe {
        let lib = LoadLibraryW(w!("newdev.dll")).context("LoadLibraryW(newdev.dll)")?;
        let proc = GetProcAddress(lib, s!("UpdateDriverForPlugAndPlayDevicesW"));
        let res = match proc {
            Some(f) => {
                let func: UpdateFn = std::mem::transmute(f);
                let mut reboot = BOOL(0);
                let ok = func(
                    HWND::default(),
                    PCWSTR(hwid_w.as_ptr()),
                    PCWSTR(inf_w.as_ptr()),
                    INSTALLFLAG_FORCE.0,
                    &mut reboot,
                );
                if ok.as_bool() {
                    Ok(())
                } else {
                    Err(anyhow!(
                        "UpdateDriverForPlugAndPlayDevicesW failed: {}",
                        windows::core::Error::from_thread()
                    ))
                }
            }
            None => Err(anyhow!("UpdateDriverForPlugAndPlayDevicesW not found in newdev.dll")),
        };
        let _ = FreeLibrary(lib);
        res
    }
}

fn remove_sudovda_devnodes() -> Result<usize> {
    type DiUninstallDeviceFn = unsafe extern "system" fn(
        HWND,
        HDEVINFO,
        *mut SP_DEVINFO_DATA,
        u32,
        *mut BOOL,
    ) -> BOOL;

    unsafe {
        let dev_info = SetupDiGetClassDevsW(
            Some(&GUID_DEVCLASS_DISPLAY),
            PCWSTR::null(),
            None,
            SETUP_DI_GET_CLASS_DEVS_FLAGS(0),
        )
        .context("SetupDiGetClassDevsW(Display)")?;
        let _guard = DevInfoList(dev_info);

        let newdev = LoadLibraryW(w!("newdev.dll")).ok();
        let di_uninstall: Option<DiUninstallDeviceFn> = newdev
            .and_then(|lib| GetProcAddress(lib, s!("DiUninstallDevice")))
            .map(|f| std::mem::transmute(f));

        let mut removed = 0usize;
        let mut idx = 0u32;
        loop {
            let mut dev_data = SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInfo(dev_info, idx, &mut dev_data).is_err() {
                break;
            }
            let matched = read_device_hwids(dev_info, &dev_data)
                .iter()
                .any(|h| h.eq_ignore_ascii_case(SUDOVDA_HWID));
            if matched {
                let ok = if let Some(func) = di_uninstall {
                    let mut reboot = BOOL(0);
                    func(HWND::default(), dev_info, &mut dev_data, 0, &mut reboot).as_bool()
                } else {
                    SetupDiCallClassInstaller(DIF_REMOVE, dev_info, Some(&dev_data)).is_ok()
                };
                if ok {
                    removed += 1;
                } else {
                    log!(
                        "vdisplay-driver: failed to remove device node #{idx}: {}",
                        windows::core::Error::from_thread()
                    );
                }
            }
            idx += 1;
        }

        if let Some(lib) = newdev {
            let _ = FreeLibrary(lib);
        }
        Ok(removed)
    }
}

fn inf_matches_sudovda(bytes: &[u8]) -> bool {
    // INF files may be UTF-8/ASCII or UTF-16LE; stripping NUL bytes handles both.
    let ascii: String = bytes
        .iter()
        .copied()
        .filter(|&b| b != 0)
        .map(|b| (b as char).to_ascii_lowercase())
        .collect();
    ascii.contains(SUDOVDA_HWID)
}

fn uninstall_sudovda_oem_infs() -> usize {
    let windir = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let inf_dir = windir.join("INF");
    let Ok(entries) = std::fs::read_dir(&inf_dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else { continue };
        let lower = name_str.to_ascii_lowercase();
        if !lower.starts_with("oem") || !lower.ends_with(".inf") {
            continue;
        }
        let Ok(bytes) = std::fs::read(entry.path()) else { continue };
        if !inf_matches_sudovda(&bytes) {
            continue;
        }
        let wname = HSTRING::from(name_str);
        if unsafe { SetupUninstallOEMInfW(&wname, SUOI_FORCEDELETE, None) }.as_bool() {
            log!("vdisplay-driver: uninstalled OEM package {name_str}");
            removed += 1;
        } else {
            log!(
                "vdisplay-driver: SetupUninstallOEMInfW({name_str}) failed: {}",
                windows::core::Error::from_thread()
            );
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Security::Cryptography::{CALG_SHA1, CryptHashCertificate};

    #[test]
    fn embedded_driver_files_are_non_empty() {
        assert!(SUDOVDA_DLL.len() > 10_000);
        assert!(SUDOVDA_INF.len() > 500);
        assert!(SUDOVDA_CAT.len() > 500);
        assert!(SUDOVDA_CER.len() > 200);
        assert!(inf_matches_sudovda(SUDOVDA_INF));
    }

    #[test]
    fn embedded_cert_sha1_matches_constant() {
        let mut hash = [0u8; 20];
        let mut len = hash.len() as u32;
        unsafe {
            CryptHashCertificate(
                None,
                CALG_SHA1,
                0,
                SUDOVDA_CER,
                Some(hash.as_mut_ptr()),
                &mut len,
            )
            .expect("CryptHashCertificate");
        }
        assert_eq!(len, 20);
        assert_eq!(hash, SUDOVDA_CERT_SHA1);
    }
}
