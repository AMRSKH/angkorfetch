use colored::*;
use std::env;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;
use sysinfo::{CpuRefreshKind, Disks, MemoryRefreshKind, Networks, RefreshKind, System};
use terminal_size::{terminal_size, Width};

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn GetDC(hWnd: *const std::ffi::c_void) -> *const std::ffi::c_void;
    fn ReleaseDC(hWnd: *const std::ffi::c_void, hDC: *const std::ffi::c_void) -> i32;
}

#[cfg(windows)]
#[link(name = "gdi32")]
extern "system" {
    fn GetDeviceCaps(hdc: *const std::ffi::c_void, nIndex: i32) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetSystemPowerStatus(lpSystemPowerStatus: *mut SYSTEM_POWER_STATUS) -> u32;
}

#[cfg(windows)]
#[repr(C)]
struct SYSTEM_POWER_STATUS {
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
    system_status_flag: u8,
    battery_life_time: u32,
    battery_full_life_time: u32,
}

fn bytes_to_string(bytes: Vec<u8>) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let u16: Vec<u16> = bytes[2..]
            .chunks(2)
            .filter(|c| c.len() == 2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16);
    }
    // Fast path: valid UTF-8
    if let Ok(s) = std::str::from_utf8(&bytes) {
        return s.to_string();
    }
    #[cfg(windows)]
    {
        extern "system" {
            fn MultiByteToWideChar(
                code_page: u32,
                flags: u32,
                lp_multi_byte_str: *const u8,
                cb_multi_byte: i32,
                lp_wide_char_str: *mut u16,
                cch_wide_char: i32,
            ) -> i32;
        }
        let len = bytes.len() as i32;
        if len > 0 {
            // Try CP_OEMCP (1) first (used by reg.exe and console utilities),
            // then fall back to CP_ACP (0).
            for &cp in &[1u32, 0u32] {
                let req = unsafe {
                    MultiByteToWideChar(cp, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0)
                };
                if req > 0 {
                    let mut wide = vec![0u16; req as usize];
                    let written = unsafe {
                        MultiByteToWideChar(cp, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), req)
                    };
                    if written > 0 {
                        return String::from_utf16_lossy(&wide[..written as usize]);
                    }
                }
            }
        }
    }
    String::from_utf8_lossy(&bytes).to_string()
}

fn run_stdout(cmd: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(cmd)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
        .and_then(|c| c.wait_with_output().ok())?;
    if output.status.success() {
        let s = bytes_to_string(output.stdout);
        let trimmed = s.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    } else {
        None
    }
}

fn run_powershell(script: &str) -> Option<String> {
    // Try the inbox Windows PowerShell first, then the cross-platform pwsh.
    run_stdout("powershell", &["-NoProfile", "-Command", script])
        .or_else(|| run_stdout("pwsh", &["-NoProfile", "-Command", script]))
}

// ── Pure parsing helper functions (testable across all platforms) ───────────

fn parse_wifi_windows(out: &str) -> String {
    let mut ssid = None;
    let mut signal = None;
    for line in out.lines() {
        let t = line.trim();
        if t.starts_with("SSID") && !t.starts_with("BSSID") {
            if let Some((_, val)) = t.split_once(':') {
                let v = val.trim();
                if !v.is_empty() {
                    ssid = Some(v.to_string());
                }
            }
        } else if t.starts_with("Signal") {
            if let Some((_, val)) = t.split_once(':') {
                let v = val.trim();
                if !v.is_empty() {
                    signal = Some(v.to_string());
                }
            }
        }
    }
    match (ssid, signal) {
        (Some(s), Some(sig)) => format!("{} ({})", s, sig),
        (Some(s), None) => s,
        _ => "None".to_string(),
    }
}

#[allow(dead_code)]
fn parse_linux_battery(cap: &str, stat: &str, design: Option<&str>, full: Option<&str>) -> String {
    let health = match (design, full) {
        (Some(d), Some(f)) => {
            let dn: f64 = d.trim().parse().unwrap_or(0.0);
            let fv: f64 = f.trim().parse().unwrap_or(0.0);
            if dn > 0.0 {
                Some((fv / dn * 100.0).round() as i64)
            } else {
                None
            }
        }
        _ => None,
    };
    match health {
        Some(h) => format!("{}% [{}] - Health {}%", cap.trim(), stat.trim(), h),
        None => format!("{}% [{}]", cap.trim(), stat.trim()),
    }
}

#[allow(dead_code)]
fn parse_macos_battery(batt: Option<&str>, cycles: Option<&str>) -> String {
    match (batt, cycles) {
        (Some(b), Some(cy)) if !cy.trim().is_empty() => {
            format!("{} - {} cycles", b.trim(), cy.trim())
        }
        (Some(b), _) => b.trim().to_string(),
        _ => "AC (No Battery)".to_string(),
    }
}

#[cfg(any(windows, test))]
fn parse_disk_support_from_strings(model: &str, bus: &str) -> String {
    let upper = format!("{} {}", model, bus).to_uppercase();
    if upper.contains("NVME") {
        "NVMe SSD".to_string()
    } else if upper.contains("SSD") {
        "SATA SSD".to_string()
    } else if upper.contains("HDD") {
        "HDD".to_string()
    } else {
        "N/A".to_string()
    }
}

#[cfg(any(windows, test))]
fn parse_ports(usb: u32, video: u32, audio: u32) -> String {
    let mut parts = Vec::new();
    if usb > 0 {
        parts.push(format!("USB x{}", usb));
    }
    if video > 0 {
        parts.push(format!("Video Out x{}", video));
    }
    if audio > 0 {
        parts.push(format!("Audio x{}", audio));
    }
    if parts.is_empty() {
        "N/A".to_string()
    } else {
        parts.join(", ")
    }
}

#[allow(dead_code)]
fn parse_package_count(output: &str, skip: usize) -> usize {
    output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count()
        .saturating_sub(skip)
}

#[allow(dead_code)]
fn validate_version_tag(tag: &str, cargo_version: &str) -> bool {
    let tag_clean = tag.strip_prefix('v').unwrap_or(tag);
    tag_clean == cargo_version
}

#[cfg(windows)]
#[derive(Default, Debug)]
struct WindowsHwData {
    serial: Option<String>,
    ram_type: Option<String>,
    ram_speed: Option<u32>,
    ram_vendor: Option<String>,
    disk_model: Option<String>,
    disk_bus: Option<String>,
    usb: u32,
    video: u32,
    audio: u32,
    bat_static: Option<f64>,
    bat_full: Option<f64>,
}

#[cfg(windows)]
impl WindowsHwData {
    fn fetch() -> Self {
        let script = "& { \
            $b = (Get-CimInstance Win32_BIOS).SerialNumber; \
            $m = Get-CimInstance Win32_PhysicalMemory | Select-Object -First 1; \
            $d = Get-CimInstance Win32_DiskDrive | Select-Object -First 1; \
            $u = @(Get-CimInstance Win32_USBControllerDevice).Count; \
            $v = @(Get-CimInstance Win32_VideoController).Count; \
            $a = @(Get-CimInstance Win32_SoundDevice).Count; \
            $bs = (Get-CimInstance -Namespace root\\wmi -ClassName BatteryStaticData -ErrorAction SilentlyContinue | Select-Object -First 1).DesignedCapacity; \
            $bf = (Get-CimInstance -Namespace root\\wmi -ClassName BatteryFullChargedCapacity -ErrorAction SilentlyContinue | Select-Object -First 1).FullChargedCapacity; \
            'Serial=' + $b; \
            'RamType=' + $m.SMBIOSMemoryType; \
            'RamSpeed=' + $m.Speed; \
            'RamVendor=' + $m.Manufacturer; \
            'DiskModel=' + $d.Model; \
            'DiskBus=' + $d.InterfaceType; \
            'Usb=' + $u; \
            'Video=' + $v; \
            'Audio=' + $a; \
            'BatStatic=' + $bs; \
            'BatFull=' + $bf \
        }";
        let mut data = Self::default();
        if let Some(out) = run_powershell(script) {
            for line in out.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    let val = v.trim();
                    if val.is_empty() {
                        continue;
                    }
                    match k.trim() {
                        "Serial" => data.serial = Some(val.to_string()),
                        "RamType" => {
                            data.ram_type = Some(match val {
                                "20" => "DDR".to_string(),
                                "21" => "DDR2".to_string(),
                                "24" => "DDR3".to_string(),
                                "26" => "DDR4".to_string(),
                                "34" => "DDR5".to_string(),
                                other => format!("N/A ({})", other),
                            });
                        }
                        "RamSpeed" => data.ram_speed = val.parse().ok(),
                        "RamVendor" => {
                            if val != "N/A" && !val.eq_ignore_ascii_case("Unknown") {
                                data.ram_vendor = Some(val.to_string());
                            }
                        }
                        "DiskModel" => data.disk_model = Some(val.to_string()),
                        "DiskBus" => data.disk_bus = Some(val.to_string()),
                        "Usb" => data.usb = val.parse().unwrap_or(0),
                        "Video" => data.video = val.parse().unwrap_or(0),
                        "Audio" => data.audio = val.parse().unwrap_or(0),
                        "BatStatic" => data.bat_static = val.parse().ok(),
                        "BatFull" => data.bat_full = val.parse().ok(),
                        _ => {}
                    }
                }
            }
        }
        data
    }
}

fn reg_val(key: &str, name: &str) -> Option<String> {
    run_stdout("reg", &["query", key, "/v", name])
        .and_then(|s| {
            s.lines().last().and_then(|line| {
                let parts: Vec<&str> = line.split("REG_SZ").collect();
                if parts.len() >= 2 {
                    Some(parts[1].trim().to_string())
                } else {
                    None
                }
            })
        })
        .filter(|s| !s.is_empty())
}

fn print_help(prog: &str) {
    println!("Usage: {} [OPTIONS]", prog);
    println!();
    println!("A fast, cross-platform system fetch tool");
    println!();
    println!("Options:");
    println!("  -h, --help              Show this help message and exit");
    println!("  -v, --version           Show version information and exit");
    println!("      --hinfo, --hard     Show detailed hardware information");
}

fn get_arch() -> String {
    if cfg!(target_os = "windows") {
        env::var("PROCESSOR_ARCHITECTURE")
            .unwrap_or_default()
            .replace("AMD64", "x86_64")
            .replace("ARM64", "aarch64")
    } else {
        run_stdout("uname", &["-m"]).unwrap_or_else(|| "N/A".to_string())
    }
}

fn get_os_name(arch: &str) -> String {
    let os = System::long_os_version().unwrap_or_else(|| "N/A".to_string());
    if cfg!(target_os = "windows") {
        let build = reg_val(
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "DisplayVersion",
        )
        .unwrap_or_default();
        if build.is_empty() {
            format!("{} [{}]", os, arch)
        } else {
            format!("{} - {} [{}]", os, build, arch)
        }
    } else {
        format!("{} [{}]", os, arch)
    }
}

fn get_host() -> String {
    System::host_name()
        .or_else(|| env::var("COMPUTERNAME").ok())
        .or_else(|| env::var("HOSTNAME").ok())
        .unwrap_or_else(|| "N/A".to_string())
}

fn get_model() -> String {
    if cfg!(target_os = "windows") {
        let manu = reg_val(
            r"HKLM\HARDWARE\DESCRIPTION\System\BIOS",
            "SystemManufacturer",
        )
        .unwrap_or_default();
        let prod = reg_val(
            r"HKLM\HARDWARE\DESCRIPTION\System\BIOS",
            "SystemProductName",
        )
        .unwrap_or_default();
        if manu.is_empty() && prod.is_empty() {
            String::new()
        } else {
            format!("{} {}", manu, prod).trim().to_string()
        }
    } else if cfg!(target_os = "linux") {
        std::fs::read_to_string("/sys/class/dmi/id/product_name")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    } else if cfg!(target_os = "macos") {
        run_stdout("sysctl", &["-n", "hw.model"]).unwrap_or_default()
    } else {
        String::new()
    }
}

fn get_serial() -> String {
    if cfg!(target_os = "windows") {
        run_powershell("(Get-CimInstance Win32_BIOS).SerialNumber")
            .unwrap_or_else(|| "N/A".to_string())
    } else if cfg!(target_os = "linux") {
        std::fs::read_to_string("/sys/class/dmi/id/product_serial")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "N/A".to_string())
    } else if cfg!(target_os = "macos") {
        run_stdout("sh", &["-c", "system_profiler SPHardwareDataType 2>/dev/null | grep 'Serial Number' | head -1 | cut -d: -f2"])
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "N/A".to_string())
    } else {
        "N/A".to_string()
    }
}

fn get_motherboard() -> String {
    if cfg!(target_os = "windows") {
        let key = r"HKLM\HARDWARE\DESCRIPTION\System\BIOS";
        let manu = reg_val(key, "BaseBoardManufacturer").unwrap_or_default();
        let prod = reg_val(key, "BaseBoardProduct").unwrap_or_default();
        let combined = format!("{} {}", manu, prod).trim().to_string();
        if combined.is_empty() {
            "N/A".to_string()
        } else {
            combined
        }
    } else if cfg!(target_os = "linux") {
        let vendor = std::fs::read_to_string("/sys/class/dmi/id/board_vendor")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let name = std::fs::read_to_string("/sys/class/dmi/id/board_name")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let combined = format!("{} {}", vendor, name).trim().to_string();
        if combined.is_empty() {
            "N/A".to_string()
        } else {
            combined
        }
    } else if cfg!(target_os = "macos") {
        run_stdout("sysctl", &["-n", "hw.model"])
            .map(|m| format!("Apple {}", m))
            .unwrap_or_else(|| "Apple".to_string())
    } else {
        "N/A".to_string()
    }
}

fn get_bios() -> String {
    if cfg!(target_os = "windows") {
        let key = r"HKLM\HARDWARE\DESCRIPTION\System\BIOS";
        let vendor = reg_val(key, "BIOSVendor").unwrap_or_default();
        let version = reg_val(key, "BIOSVersion").unwrap_or_default();
        let combined = format!("{} {}", vendor, version).trim().to_string();
        if combined.is_empty() {
            "N/A".to_string()
        } else {
            combined
        }
    } else if cfg!(target_os = "linux") {
        let vendor = std::fs::read_to_string("/sys/class/dmi/id/bios_vendor")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let version = std::fs::read_to_string("/sys/class/dmi/id/bios_version")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let combined = format!("{} {}", vendor, version).trim().to_string();
        if combined.is_empty() {
            "N/A".to_string()
        } else {
            combined
        }
    } else {
        "N/A".to_string()
    }
}

fn get_uptime() -> String {
    let secs = System::uptime();
    let d = secs / 86400;
    let h = (secs % 86400) / 3600;
    let m = (secs % 3600) / 60;
    let mut parts = Vec::new();
    if d > 0 {
        parts.push(format!("{}d", d));
    }
    if h > 0 {
        parts.push(format!("{}h", h));
    }
    parts.push(format!("{}m", m));
    parts.join(" ")
}

fn fmt_cpu_brand(model: &str) -> String {
    model
        .replace("(R)", "®")
        .replace("(TM)", "™")
        .replace(" CPU", "")
        .replace(" @ 0.00GHz", "")
}

fn get_cpu_info(sys: &System) -> String {
    let cpus = sys.cpus();
    if cpus.is_empty() {
        return "N/A".to_string();
    }
    let model = fmt_cpu_brand(cpus[0].brand().trim());
    let freq = cpus[0].frequency() as f64 / 1000.0;
    format!("{} ({} cores) @ {:.2} GHz", model, cpus.len(), freq)
}

/// True for PCI display controllers: base class `0x03` covers VGA (`0x0300`), 3D (`0x0302`),
/// and other display adapters (`0x0380`).
#[cfg(any(target_os = "linux", test))]
fn parse_pci_gpu_class(class: &str) -> Option<bool> {
    let hex = class.trim().strip_prefix("0x")?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|value| value >> 16 == 0x03)
}

#[cfg(any(target_os = "linux", test))]
fn pci_gpu_vendor_name(vendor_id: &str) -> &'static str {
    match vendor_id
        .trim()
        .trim_start_matches("0x")
        .to_ascii_lowercase()
        .as_str()
    {
        "10de" => "NVIDIA",
        "1002" => "AMD",
        "8086" => "Intel",
        "1af4" => "Virtio GPU",
        "15ad" => "VMware",
        "1234" => "QEMU",
        _ => "PCI GPU",
    }
}

/// Report `None` only when all visible PCI devices could be checked.
#[cfg(any(target_os = "linux", test))]
fn scan_pci_gpu(directory: &std::path::Path) -> &'static str {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return "N/A";
    };
    let mut no_adapter = "None";
    for entry in entries {
        let Ok(entry) = entry else {
            no_adapter = "N/A";
            continue;
        };
        let path = entry.path();
        let class = std::fs::read_to_string(path.join("class"))
            .ok()
            .and_then(|class| parse_pci_gpu_class(&class));
        match class {
            Some(true) => {
                let vendor = std::fs::read_to_string(path.join("vendor")).unwrap_or_default();
                return pci_gpu_vendor_name(&vendor);
            }
            Some(false) => {}
            None => no_adapter = "N/A",
        }
    }
    no_adapter
}

fn gpu_adapter_name(name: &str) -> Option<&str> {
    let name = name.trim();
    if name.is_empty()
        || ["Unknown", "N/A", "None"]
            .iter()
            .any(|placeholder| name.eq_ignore_ascii_case(placeholder))
    {
        return None;
    }
    Some(name)
}

#[cfg(any(target_os = "linux", test))]
fn parse_lspci_gpu(output: &str) -> Option<&str> {
    output.lines().find_map(|line| {
        let (_, description) = line.trim_start().split_once(char::is_whitespace)?;
        let (class, name) = description.trim_start().split_once(':')?;
        match class {
            "VGA compatible controller" | "3D controller" | "Display controller" => {
                gpu_adapter_name(name)
            }
            _ => None,
        }
    })
}

#[cfg(target_os = "linux")]
fn get_gpu() -> String {
    run_stdout("lspci", &[])
        .as_deref()
        .and_then(parse_lspci_gpu)
        .unwrap_or_else(|| scan_pci_gpu(std::path::Path::new("/sys/bus/pci/devices")))
        .to_string()
}

#[cfg(not(target_os = "linux"))]
fn get_gpu() -> String {
    if cfg!(target_os = "windows") {
        // Enumerate all subkeys of the display class (0000, 0001, ...)
        // and return the first one that has a DriverDesc value.
        let class_key =
            r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        if let Some(out) = run_stdout("reg", &["query", class_key]) {
            let mut gpu_names: Vec<String> = out
                .lines()
                .filter(|l| l.starts_with("HKEY_"))
                .filter_map(|subkey| reg_val(subkey.trim(), "DriverDesc"))
                .filter(|name| gpu_adapter_name(name).is_some())
                .collect();
            gpu_names.dedup();
            if !gpu_names.is_empty() {
                return gpu_names.join(" / ");
            }
        }
        "N/A".to_string()
    } else if cfg!(target_os = "macos") {
        run_stdout("sh", &["-c", "system_profiler SPDisplaysDataType 2>/dev/null | grep 'Chipset Model' | head -1 | cut -d: -f2"])
            .as_deref()
            .and_then(gpu_adapter_name)
            .unwrap_or("N/A")
            .to_string()
    } else {
        "N/A".to_string()
    }
}

fn get_gpu_usage() -> String {
    if let Some(out) = run_stdout(
        "nvidia-smi",
        &[
            "--query-gpu=utilization.gpu",
            "--format=csv,noheader,nounits",
        ],
    ) {
        if let Some(first) = out.lines().next() {
            if let Ok(n) = first.trim().parse::<u32>() {
                return format!("{}%", n);
            }
        }
    }
    if cfg!(target_os = "linux") {
        // Scan all DRM card entries; avoids hardcoding card0/card1.
        if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
            let mut cards: Vec<_> = entries
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().starts_with("card"))
                .collect();
            cards.sort_by_key(|e| e.file_name());
            for entry in cards {
                let p = entry.path().join("device/gpu_busy_percent");
                if let Ok(s) = std::fs::read_to_string(&p) {
                    let t = s.trim();
                    if !t.is_empty() {
                        return format!("{}%", t);
                    }
                }
            }
        }
    }
    "N/A".to_string()
}

fn get_memory(sys: &System) -> String {
    let total = sys.total_memory() as f64 / 1_073_741_824.0;
    let used = sys.used_memory() as f64 / 1_073_741_824.0;
    let pct = if total > 0.0 {
        (used / total) * 100.0
    } else {
        0.0
    };
    format!("{:.1} GiB / {:.1} GiB ({:.0}%)", used, total, pct)
}

fn get_ram_type() -> String {
    if cfg!(target_os = "windows") {
        run_powershell("$t=(Get-CimInstance Win32_PhysicalMemory | Select-Object -First 1).SMBIOSMemoryType; switch($t){20{'DDR'}21{'DDR2'}24{'DDR3'}26{'DDR4'}34{'DDR5'}default{\"N/A ($t)\"}}")
            .unwrap_or_else(|| "N/A".to_string())
    } else if cfg!(target_os = "linux") {
        run_stdout(
            "sh",
            &[
                "-c",
                "dmidecode -t memory 2>/dev/null | grep 'Type:' | head -1 | cut -d: -f2",
            ],
        )
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "N/A".to_string())
    } else if cfg!(target_os = "macos") {
        run_stdout("sh", &["-c", "system_profiler SPMemoryDataType 2>/dev/null | grep 'Type:' | head -1 | cut -d: -f2"])
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "N/A".to_string())
    } else {
        "N/A".to_string()
    }
}

fn get_ram_speed_mhz() -> Option<u32> {
    if cfg!(target_os = "windows") {
        run_powershell("(Get-CimInstance Win32_PhysicalMemory | Select-Object -First 1).Speed")
            .and_then(|s| s.trim().parse::<u32>().ok())
    } else if cfg!(target_os = "linux") {
        run_stdout(
            "sh",
            &["-c", "dmidecode -t memory 2>/dev/null | grep -m1 -E 'Speed:[[:space:]]+[0-9]+ MT/s' | grep -oE '[0-9]+'"],
        )
        .and_then(|s| s.trim().parse::<u32>().ok())
    } else if cfg!(target_os = "macos") {
        run_stdout(
            "sh",
            &[
                "-c",
                "system_profiler SPMemoryDataType 2>/dev/null | grep -m1 Speed | grep -oE '[0-9]+'",
            ],
        )
        .and_then(|s| s.trim().parse::<u32>().ok())
    } else {
        None
    }
}

fn get_ram_manufacturer() -> String {
    if cfg!(target_os = "windows") {
        run_powershell(
            "(Get-CimInstance Win32_PhysicalMemory | Select-Object -First 1).Manufacturer",
        )
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "N/A" && !s.eq_ignore_ascii_case("Unknown"))
        .unwrap_or_default()
    } else if cfg!(target_os = "linux") {
        run_stdout(
            "sh",
            &["-c", "dmidecode -t memory 2>/dev/null | grep -m1 -E 'Manufacturer:[[:space:]]*[^ ]' | cut -d: -f2"],
        )
        .map(|s| s.trim().to_string())
        .filter(|s| {
            !s.is_empty()
                && !s.eq_ignore_ascii_case("N/A")
                && !s.eq_ignore_ascii_case("Unknown")
                && !s.eq_ignore_ascii_case("Not Specified")
        })
        .unwrap_or_default()
    } else if cfg!(target_os = "macos") {
        run_stdout(
            "sh",
            &["-c", "system_profiler SPMemoryDataType 2>/dev/null | grep -m1 Manufacturer | cut -d: -f2"],
        )
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
    } else {
        String::new()
    }
}

#[allow(dead_code)]
/// Combines RAM type, speed and (when available) manufacturer into one
/// readable line, e.g. "DDR4 @ 3200 MHz (Corsair)".
fn get_ram_details() -> String {
    let ty = get_ram_type();
    let speed = get_ram_speed_mhz();
    let vendor = get_ram_manufacturer();

    let base = match speed {
        Some(mhz) if mhz > 0 => format!("{} @ {} MHz", ty, mhz),
        _ => ty,
    };

    if vendor.is_empty() {
        base
    } else {
        format!("{} ({})", base, vendor)
    }
}

fn get_disk() -> String {
    let disks = Disks::new_with_refreshed_list();
    let total: u64 = disks.iter().map(|d| d.total_space()).sum();
    let avail: u64 = disks.iter().map(|d| d.available_space()).sum();
    let used = total - avail;
    let total_gb = total as f64 / 1_000_000_000.0;
    let used_gb = used as f64 / 1_000_000_000.0;
    let pct = if total > 0 {
        (used as f64 / total as f64) * 100.0
    } else {
        0.0
    };
    format!("{:.1} GiB / {:.1} GiB ({:.0}%)", used_gb, total_gb, pct)
}

/// Brand/model string of the primary disk, e.g. "Samsung SSD 970 EVO Plus 1TB".
fn get_disk_model() -> String {
    if cfg!(target_os = "windows") {
        run_powershell("(Get-CimInstance Win32_DiskDrive | Select-Object -First 1).Model")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "N/A".to_string())
    } else if cfg!(target_os = "linux") {
        run_stdout(
            "sh",
            &[
                "-c",
                "for d in /sys/block/*/device/model; do v=$(cat \"$d\" 2>/dev/null | sed 's/[[:space:]]*$//'); [ -n \"$v\" ] && echo \"$v\" && break; done",
            ],
        )
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "N/A".to_string())
    } else if cfg!(target_os = "macos") {
        run_stdout(
            "sh",
            &[
                "-c",
                "system_profiler SPNVMeDataType SPSerialATADataType 2>/dev/null | grep -m1 -E '(Device Name|Model):' | cut -d: -f2",
            ],
        )
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "N/A".to_string())
    } else {
        "N/A".to_string()
    }
}

/// Storage medium classification (NVMe SSD / SATA SSD / HDD).
fn get_disk_support() -> String {
    if cfg!(target_os = "windows") {
        let model =
            run_powershell("(Get-CimInstance Win32_DiskDrive | Select-Object -First 1).Model")
                .unwrap_or_default();
        let bus = run_powershell(
            "(Get-CimInstance Win32_DiskDrive | Select-Object -First 1).InterfaceType",
        )
        .unwrap_or_default();
        let upper = format!("{} {}", model, bus).to_uppercase();
        if upper.contains("NVME") {
            "NVMe SSD".to_string()
        } else if upper.contains("SSD") {
            "SATA SSD".to_string()
        } else if upper.contains("HDD") {
            "HDD".to_string()
        } else {
            "N/A".to_string()
        }
    } else if cfg!(target_os = "linux") {
        run_stdout(
            "sh",
            &[
                "-c",
                "d=$(lsblk -dno NAME,TYPE 2>/dev/null | awk '$2==\"disk\"{print $1; exit}'); \
                 if echo \"$d\" | grep -q '^nvme'; then echo 'NVMe SSD'; \
                 elif [ \"$(cat /sys/block/$d/queue/rotational 2>/dev/null)\" = '0' ]; then echo 'SATA SSD'; \
                 elif [ -n \"$d\" ]; then echo HDD; else echo N/A; fi",
            ],
        )
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "N/A".to_string())
    } else if cfg!(target_os = "macos") {
        run_stdout(
            "sh",
            &[
                "-c",
                "if system_profiler SPNVMeDataType 2>/dev/null | grep -q .; then echo 'NVMe SSD'; \
                 else system_profiler SPStorageDataType 2>/dev/null | grep -m1 'Medium Type' | cut -d: -f2; fi",
            ],
        )
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "N/A".to_string())
    } else {
        "N/A".to_string()
    }
}

fn get_display() -> String {
    if cfg!(target_os = "windows") {
        #[cfg(windows)]
        {
            unsafe {
                let hdc = GetDC(std::ptr::null());
                if hdc.is_null() {
                    return "N/A".to_string();
                }
                let w = GetDeviceCaps(hdc, 8);
                let h = GetDeviceCaps(hdc, 10);
                let r = GetDeviceCaps(hdc, 116);
                ReleaseDC(std::ptr::null(), hdc);
                if w > 0 && h > 0 {
                    format!("{}x{} @ {}Hz", w, h, if r > 0 { r } else { 60 })
                } else {
                    "N/A".to_string()
                }
            }
        }
        #[cfg(not(windows))]
        {
            "N/A".to_string()
        }
    } else if cfg!(target_os = "linux") {
        // Pick the mode line marked with '*' (the currently active mode),
        // which carries both the resolution and the true refresh rate.
        run_stdout(
            "sh",
            &[
                "-c",
                "xrandr --current 2>/dev/null | awk '/\\*/{print $1, $2; exit}' | tr -d '*+'",
            ],
        )
        .and_then(|s| {
            let parts: Vec<&str> = s.split_whitespace().collect();
            if parts.len() >= 2 {
                let hz: f64 = parts[1].parse().unwrap_or(0.0);
                Some(format!("{} @ {:.0}Hz", parts[0], hz))
            } else if !s.trim().is_empty() {
                Some(s.trim().to_string())
            } else {
                None
            }
        })
        .or_else(|| {
            // Fallback 1: awk on xrandr connected line (BusyBox-safe, no grep -oP)
            run_stdout(
                "sh",
                &["-c", "xrandr 2>/dev/null | awk '/ connected/{match($0,/[0-9]+x[0-9]+/); print substr($0,RSTART,RLENGTH); exit}'"],
            )
        })
        .or_else(|| {
            // Fallback 2: wlr-randr for native Wayland compositors
            run_stdout(
                "sh",
                &["-c", "wlr-randr 2>/dev/null | awk '/Enabled: yes/{found=1} found && /\\\"/{match($0,/[0-9]+x[0-9]+/); if(RLENGTH>0){print substr($0,RSTART,RLENGTH); exit}}'"],
            )
        })
        .or_else(|| {
            // Fallback 3: /sys/class/drm/*/modes (kernel DRM, works without X/Wayland)
            run_stdout(
                "sh",
                &["-c", "for f in /sys/class/drm/*/modes; do [ -s \"$f\" ] && awk 'NR==1{print; exit}' \"$f\" && break; done 2>/dev/null"],
            )
        })
        .unwrap_or_else(|| "N/A".to_string())
    } else if cfg!(target_os = "macos") {
        run_stdout(
            "sh",
            &[
                "-c",
                "system_profiler SPDisplaysDataType 2>/dev/null | grep Resolution | head -1",
            ],
        )
        .map(|s| s.replace("Resolution:", "").trim().to_string())
        .unwrap_or_else(|| "N/A".to_string())
    } else {
        "N/A".to_string()
    }
}

fn get_ports() -> String {
    if cfg!(target_os = "windows") {
        let usb = run_powershell("@(Get-CimInstance Win32_USBControllerDevice).Count")
            .unwrap_or_default();
        let video =
            run_powershell("@(Get-CimInstance Win32_VideoController).Count").unwrap_or_default();
        let audio =
            run_powershell("@(Get-CimInstance Win32_SoundDevice).Count").unwrap_or_default();
        let mut parts = Vec::new();
        if let Ok(n) = usb.trim().parse::<u32>() {
            if n > 0 {
                parts.push(format!("USB x{}", n));
            }
        }
        if let Ok(n) = video.trim().parse::<u32>() {
            if n > 0 {
                parts.push(format!("Video Out x{}", n));
            }
        }
        if let Ok(n) = audio.trim().parse::<u32>() {
            if n > 0 {
                parts.push(format!("Audio x{}", n));
            }
        }
        if parts.is_empty() {
            "N/A".to_string()
        } else {
            parts.join(", ")
        }
    } else if cfg!(target_os = "linux") {
        let mut parts = Vec::new();
        if let Some(out) = run_stdout("sh", &["-c", "lsusb 2>/dev/null | wc -l"]) {
            if let Ok(n) = out.trim().parse::<u32>() {
                if n > 0 {
                    parts.push(format!("USB x{}", n));
                }
            }
        }
        if let Some(out) = run_stdout(
            "sh",
            &["-c", "for f in /sys/class/drm/*/status; do grep -q '^connected' \"$f\" 2>/dev/null && echo 1; done | wc -l"],
        ) {
            if let Ok(n) = out.trim().parse::<u32>() { if n > 0 { parts.push(format!("Video Out x{}", n)); } }
        }
        if run_stdout("sh", &["-c", "lspci 2>/dev/null | grep -i audio | head -1"]).is_some() {
            parts.push("Audio".to_string());
        }
        if parts.is_empty() {
            "N/A".to_string()
        } else {
            parts.join(", ")
        }
    } else if cfg!(target_os = "macos") {
        let mut parts = Vec::new();
        if let Some(out) = run_stdout(
            "sh",
            &[
                "-c",
                "system_profiler SPUSBDataType 2>/dev/null | grep -c 'Product ID'",
            ],
        ) {
            if let Ok(n) = out.trim().parse::<u32>() {
                if n > 0 {
                    parts.push(format!("USB x{}", n));
                }
            }
        }
        if run_stdout(
            "sh",
            &[
                "-c",
                "system_profiler SPAudioDataType 2>/dev/null | head -1",
            ],
        )
        .is_some()
        {
            parts.push("Audio".to_string());
        }
        if parts.is_empty() {
            "N/A".to_string()
        } else {
            parts.join(", ")
        }
    } else {
        "N/A".to_string()
    }
}

fn get_wifi() -> String {
    if cfg!(target_os = "windows") {
        if let Some(out) = run_stdout("netsh", &["wlan", "show", "interfaces"]) {
            parse_wifi_windows(&out)
        } else {
            "None".to_string()
        }
    } else if cfg!(target_os = "linux") {
        let ssid = run_stdout("sh", &["-c", "iwgetid -r 2>/dev/null"]).filter(|s| !s.is_empty());
        let signal = run_stdout(
            "sh",
            &[
                "-c",
                "nmcli -t -f active,signal dev wifi 2>/dev/null | awk -F: '$1==\"yes\"{print $2; exit}'",
            ],
        )
        .filter(|s| !s.is_empty());
        match (ssid, signal) {
            (Some(s), Some(sig)) => format!("{} ({}%)", s, sig),
            (Some(s), None) => s,
            _ => "None".to_string(),
        }
    } else if cfg!(target_os = "macos") {
        run_stdout(
            "sh",
            &[
                "-c",
                "dev=$(networksetup -listallhardwareports 2>/dev/null | awk '/Wi-Fi|AirPort/{getline; print $2}'); \
                 [ -n \"$dev\" ] && networksetup -getairportnetwork \"$dev\" 2>/dev/null | sed -E 's/^Current Wi-Fi Network:\\s*//' | grep -v 'Error' || \
                 /System/Library/PrivateFrameworks/Apple80211.framework/Versions/Current/Resources/airport -I 2>/dev/null | grep ' SSID' | cut -d: -f2",
            ],
        )
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "None".to_string())
    } else {
        "None".to_string()
    }
}

fn get_shell() -> String {
    if cfg!(target_os = "windows") {
        if env::var("PSModulePath").is_ok() {
            return "PowerShell".to_string();
        }
        env::var("COMSPEC")
            .ok()
            .and_then(|p| {
                std::path::Path::new(&p)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| "cmd".to_string())
    } else {
        env::var("SHELL")
            .ok()
            .and_then(|p| {
                std::path::Path::new(&p)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| "N/A".to_string())
    }
}

fn get_terminal() -> String {
    if cfg!(target_os = "windows") {
        env::var("WT_SESSION")
            .ok()
            .map(|_| "Windows Terminal".to_string())
            .or_else(|| env::var("TERM_PROGRAM").ok())
            .or_else(|| Some(env::var("TERM").unwrap_or_else(|_| "console".to_string())))
            .unwrap_or_else(|| "console".to_string())
    } else {
        env::var("TERM_PROGRAM")
            .ok()
            .or_else(|| env::var("TERM").ok())
            .unwrap_or_else(|| "N/A".to_string())
    }
}

fn get_de() -> String {
    if cfg!(target_os = "windows") {
        "Windows Explorer".to_string()
    } else if cfg!(target_os = "macos") {
        "Aqua".to_string()
    } else {
        env::var("XDG_CURRENT_DESKTOP")
            .or_else(|_| env::var("DESKTOP_SESSION"))
            .or_else(|_| env::var("GDMSESSION"))
            .unwrap_or_else(|_| "None".to_string())
    }
}

fn get_packages() -> String {
    let mut parts: Vec<String> = Vec::new();

    if cfg!(target_os = "windows") {
        if let Some(out) = run_stdout("winget", &["list"]) {
            let n = out.lines().count().saturating_sub(2);
            if n > 0 {
                parts.push(format!("{}(winget)", n));
            }
        }
        if let Some(out) = run_stdout("npm", &["list", "-g", "--depth=0"]) {
            let n = out.lines().count().saturating_sub(1);
            if n > 0 {
                parts.push(format!("{}(npm)", n));
            }
        }
        if let Some(out) = run_stdout(
            "reg",
            &[
                "query",
                r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall",
            ],
        ) {
            let n = out.lines().filter(|l| l.starts_with("HKEY_")).count();
            if n > 0 {
                parts.push(format!("{}(apps)", n));
            }
        }
    } else if cfg!(target_os = "linux") {
        // Run only package managers that are actually installed; count accurately.
        // dpkg-query: no header lines, one '.' per package.
        // snap list: first line is a header.
        // npm list: first line is the tree root; apply a per-command timeout.
        use std::process::Command;
        struct PkgCmd {
            cmd: &'static str,
            args: &'static [&'static str],
            label: &'static str,
            skip: usize,
        }
        let pkg_cmds = [
            PkgCmd {
                cmd: "dpkg-query",
                args: &["-f", ".\n", "-W"],
                label: "dpkg",
                skip: 0,
            },
            PkgCmd {
                cmd: "rpm",
                args: &["-qa"],
                label: "rpm",
                skip: 0,
            },
            PkgCmd {
                cmd: "pacman",
                args: &["-Q"],
                label: "pacman",
                skip: 0,
            },
            PkgCmd {
                cmd: "apk",
                args: &["info"],
                label: "apk",
                skip: 0,
            },
            PkgCmd {
                cmd: "flatpak",
                args: &["list"],
                label: "flatpak",
                skip: 0,
            },
            PkgCmd {
                cmd: "snap",
                args: &["list"],
                label: "snap",
                skip: 1,
            },
            PkgCmd {
                cmd: "npm",
                args: &["list", "-g", "--depth=0"],
                label: "npm",
                skip: 1,
            },
        ];
        for pc in &pkg_cmds {
            // Skip commands not on PATH to avoid slow "not found" delays
            if Command::new("sh")
                .args(["-c", &format!("command -v {} >/dev/null 2>&1", pc.cmd)])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                if let Some(out) = run_stdout(pc.cmd, pc.args) {
                    let n = out.lines().count().saturating_sub(pc.skip);
                    if n > 0 {
                        parts.push(format!("{}({})", n, pc.label));
                    }
                }
            }
        }
    } else if cfg!(target_os = "macos") {
        for path in &["/opt/homebrew/bin/brew", "/usr/local/bin/brew"] {
            if let Some(out) = run_stdout(path, &["list"]) {
                let n = out.lines().count();
                if n > 0 {
                    parts.push(format!("{}(brew)", n));
                    break;
                }
            }
        }
        if let Some(out) = run_stdout("npm", &["list", "-g", "--depth=0"]) {
            let n = out.lines().count().saturating_sub(1);
            if n > 0 {
                parts.push(format!("{}(npm)", n));
            }
        }
    }

    if parts.is_empty() {
        "None".to_string()
    } else {
        parts.join(", ")
    }
}

fn get_battery() -> String {
    if cfg!(target_os = "windows") {
        #[cfg(windows)]
        {
            let mut bat_pct = 0u8;
            let mut bat_ac = 1u8;
            unsafe {
                let mut status: SYSTEM_POWER_STATUS = std::mem::zeroed();
                if GetSystemPowerStatus(&mut status) != 0 {
                    bat_pct = status.battery_life_percent;
                    bat_ac = status.ac_line_status;
                }
            }
            if bat_pct > 0 || bat_ac != 1 {
                let s = match bat_ac {
                    0 => "Discharging",
                    1 => "AC",
                    _ => "N/A",
                };
                let health = run_powershell(
                    "$d=(Get-CimInstance -Namespace root\\wmi -ClassName BatteryStaticData -ErrorAction SilentlyContinue | Select-Object -First 1).DesignedCapacity; \
                     $f=(Get-CimInstance -Namespace root\\wmi -ClassName BatteryFullChargedCapacity -ErrorAction SilentlyContinue | Select-Object -First 1).FullChargedCapacity; \
                     if($d -and $f -and $d -gt 0){[math]::Round(($f/$d)*100)}",
                )
                .and_then(|h| h.trim().parse::<u32>().ok());
                match health {
                    Some(h) => format!("{}% [{}] - Health {}%", bat_pct, s, h),
                    None => format!("{}% [{}]", bat_pct, s),
                }
            } else {
                "AC (No Battery)".to_string()
            }
        }
        #[cfg(not(windows))]
        {
            "AC".to_string()
        }
    } else if cfg!(target_os = "linux") {
        // Scan all power_supply entries for a battery (type == "Battery")
        // instead of assuming BAT0. Handles BAT1, macsmc-battery, etc.
        let bat_dir = std::fs::read_dir("/sys/class/power_supply")
            .ok()
            .and_then(|entries| {
                entries.filter_map(|e| e.ok()).find(|e| {
                    let mut p = e.path();
                    p.push("type");
                    std::fs::read_to_string(&p)
                        .map(|t| t.trim().eq_ignore_ascii_case("Battery"))
                        .unwrap_or(false)
                })
            })
            .map(|e| e.path());

        if let Some(base) = bat_dir {
            let cap = std::fs::read_to_string(base.join("capacity")).ok();
            let stat = std::fs::read_to_string(base.join("status")).ok();
            match (cap, stat) {
                (Some(c), Some(s)) => {
                    let design = std::fs::read_to_string(base.join("energy_full_design"))
                        .or_else(|_| std::fs::read_to_string(base.join("charge_full_design")))
                        .ok();
                    let full = std::fs::read_to_string(base.join("energy_full"))
                        .or_else(|_| std::fs::read_to_string(base.join("charge_full")))
                        .ok();
                    parse_linux_battery(&c, &s, design.as_deref(), full.as_deref())
                }
                _ => "AC (No Battery)".to_string(),
            }
        } else {
            "AC (No Battery)".to_string()
        }
    } else if cfg!(target_os = "macos") {
        let batt = run_stdout("sh", &["-c", "pmset -g batt 2>/dev/null | tail -1"])
            .filter(|s| s.contains("%"));
        // Use -rn AppleSmartBattery -w0 and parse the exact "CycleCount" key to
        // avoid matching other numeric values in ioreg -l output.
        let cycles = run_stdout(
            "sh",
            &[
                "-c",
                r#"ioreg -rn AppleSmartBattery -w0 2>/dev/null | awk -F'"' '/"CycleCount"/{print $4; exit}'"#,
            ],
        );
        parse_macos_battery(batt.as_deref(), cycles.as_deref())
    } else {
        "AC".to_string()
    }
}

fn get_ip() -> String {
    let networks = Networks::new_with_refreshed_list();
    for (name, data) in &networks {
        for ipnet in data.ip_networks() {
            let ip = ipnet.addr;
            if ip.is_ipv4() && !ip.is_loopback() {
                return format!("{} ({})", ip, name);
            }
        }
    }
    "Disconnected".to_string()
}

// ── Container & environment detection (Linux) ───────────────────────────────
//
// Detection is file-driven: /proc and /sys/fs/cgroup are plain text, so no
// crate, subprocess, or elevated privilege is needed. Every reader returns
// `Option`; a missing or malformed file drops the matching row instead of
// printing a guessed number.

/// cgroup v2 membership from the `0::/path` line of `/proc/self/cgroup`.
#[cfg(any(target_os = "linux", test))]
fn parse_cgroup_v2_path(text: &str) -> Option<String> {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("0::") {
            return Some(rest.trim().trim_start_matches('/').to_string());
        }
    }
    None
}

/// cgroup v1 membership for one controller, e.g. `4:cpu,cpuacct:/docker/abc`.
#[cfg(any(target_os = "linux", test))]
fn parse_cgroup_v1_path(text: &str, controller: &str) -> Option<String> {
    for line in text.lines() {
        let fields: Vec<&str> = line.splitn(3, ':').collect();
        if fields.len() == 3 && fields[1].split(',').any(|c| c == controller) {
            return Some(fields[2].trim().trim_start_matches('/').to_string());
        }
    }
    None
}

/// cgroup v2 `cpu.max`: `"<quota> <period>"`; `max` or a zero field is unlimited.
#[cfg(any(target_os = "linux", test))]
fn parse_cpu_max(text: &str) -> Option<(u64, u64)> {
    let mut parts = text.split_whitespace();
    let quota = parts.next()?;
    let period = parts.next()?;
    if quota == "max" {
        return None;
    }
    let quota: u64 = quota.parse().ok()?;
    let period: u64 = period.parse().ok()?;
    if quota == 0 || period == 0 {
        return None;
    }
    Some((quota, period))
}

/// cgroup v1 quota/period pair; `-1` (and any non-positive value) is unlimited,
/// and a missing period falls back to the kernel default of 100000.
#[cfg(any(target_os = "linux", test))]
fn parse_cpu_quota_v1(quota: &str, period: &str) -> Option<(u64, u64)> {
    let quota: i64 = quota.trim().parse().ok()?;
    if quota <= 0 {
        return None;
    }
    let period = period
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|p| *p > 0)
        .unwrap_or(100_000);
    Some((quota as u64, period))
}

/// cgroup v2 `cpu.stat` `usage_usec` line, in microseconds.
#[cfg(any(target_os = "linux", test))]
fn parse_cpu_stat_usage(text: &str) -> Option<u64> {
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        if fields.next() == Some("usage_usec") {
            return fields.next()?.parse().ok();
        }
    }
    None
}

/// cgroup v1 `cpuacct.usage`, stored in nanoseconds, converted to microseconds.
#[cfg(any(target_os = "linux", test))]
fn parse_cpuacct_usage(text: &str) -> Option<u64> {
    let nanoseconds: u64 = text.trim().parse().ok()?;
    Some(nanoseconds / 1000)
}

/// Number of CPUs in a cpuset list such as `"0-3,8-9"` (6).
#[cfg(any(target_os = "linux", test))]
fn parse_cpuset_count(text: &str) -> Option<usize> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut total: usize = 0;
    for part in text.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return None;
        }
        match part.split_once('-') {
            Some((low, high)) => {
                let low: usize = low.trim().parse().ok()?;
                let high: usize = high.trim().parse().ok()?;
                let size = high.checked_sub(low)?.checked_add(1)?;
                total = total.checked_add(size)?;
            }
            None => {
                part.parse::<usize>().ok()?;
                total = total.checked_add(1)?;
            }
        }
    }
    if total == 0 {
        None
    } else {
        Some(total)
    }
}

/// A memory limit in bytes. `max`, `0`, and values at or above 1 << 60 (which
/// covers the cgroup v1 sentinel 9223372036854771712) mean "unlimited".
#[cfg(any(target_os = "linux", test))]
fn parse_cgroup_limit_bytes(text: &str) -> Option<u64> {
    let text = text.trim();
    if text.is_empty() || text == "max" {
        return None;
    }
    let bytes: u64 = text.parse().ok()?;
    if bytes == 0 || bytes >= (1u64 << 60) {
        return None;
    }
    Some(bytes)
}

/// A plain numeric cgroup field; `max` and any other text yield `None`.
#[cfg(any(target_os = "linux", test))]
fn parse_u64_field(text: &str) -> Option<u64> {
    text.trim().parse().ok()
}

/// Real and effective UID from `/proc/self/status`.
#[cfg(any(target_os = "linux", test))]
fn parse_proc_uid(text: &str) -> Option<(u32, u32)> {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            let mut ids = rest.split_whitespace();
            let real: u32 = ids.next()?.parse().ok()?;
            let effective: u32 = ids.next()?.parse().ok()?;
            return Some((real, effective));
        }
    }
    None
}

/// `NoNewPrivs` flag from `/proc/self/status`.
#[cfg(any(target_os = "linux", test))]
fn parse_no_new_privs(text: &str) -> Option<bool> {
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("NoNewPrivs:") {
            return rest.trim().parse::<u8>().ok().map(|flag| flag != 0);
        }
    }
    None
}

/// WSL kernel marker: `WSL2` for the microsoft-standard kernel, `WSL` for the
/// older 4.x one.
#[cfg(any(target_os = "linux", test))]
fn parse_wsl_marker(kernel: &str) -> Option<&'static str> {
    let kernel = kernel.to_ascii_lowercase();
    if kernel.contains("microsoft-standard") || kernel.contains("wsl2") {
        Some("WSL2")
    } else if kernel.contains("microsoft") {
        Some("WSL")
    } else {
        None
    }
}

/// Hypervisor or cloud vendor from DMI strings and the cpuid hypervisor flag.
#[cfg(any(target_os = "linux", test))]
fn parse_virt_vendor(product: &str, vendor: &str, cpuinfo: &str) -> Option<&'static str> {
    let hay = format!("{product} {vendor} {cpuinfo}").to_ascii_lowercase();
    const MARKERS: [(&str, &str); 12] = [
        ("amazon ec2", "Amazon EC2"),
        ("google compute engine", "Google Compute Engine"),
        ("digitalocean", "DigitalOcean"),
        ("microsoft azure", "Microsoft Azure"),
        ("vmware", "VMware"),
        ("virtualbox", "VirtualBox"),
        ("innotek", "VirtualBox"),
        ("kvm", "KVM"),
        ("qemu", "QEMU"),
        ("xen", "Xen"),
        ("bochs", "Bochs"),
        ("hyper-v", "Hyper-V"),
    ];
    for (marker, name) in MARKERS {
        if hay.contains(marker) {
            return Some(name);
        }
    }
    // Microsoft DMI alone is not proof: a bare-metal Surface also reports
    // `Microsoft Corporation`. The guest signature is the pair — product_name
    // `Virtual Machine` *and* vendor `Microsoft Corporation` — and it holds on
    // arm64, where /proc/cpuinfo has no `hypervisor` token at all.
    let microsoft = hay.contains("microsoft corporation");
    let virtual_machine = hay.contains("virtual machine");
    if microsoft && virtual_machine {
        return Some("Hyper-V");
    }
    // On x86 the cpuid flag is the general proof; Microsoft + flag is still the
    // Hyper-V family, anything else with the flag is a generic hypervisor.
    if hay.contains("hypervisor") {
        if microsoft {
            return Some("Hyper-V");
        }
        return Some("Hypervisor");
    }
    None
}

/// Lowercases only when there is something to lower, so a caller that already
/// lowered `/proc` text (the ~100 KB `mountinfo`) is not charged twice.
#[cfg(any(target_os = "linux", test))]
fn ascii_lower(text: &str) -> std::borrow::Cow<'_, str> {
    if text.bytes().any(|byte| byte.is_ascii_uppercase()) {
        std::borrow::Cow::Owned(text.to_ascii_lowercase())
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// Container runtime marker: `Docker`, `Podman`, or `LXC/LXD`.
#[cfg(any(target_os = "linux", test))]
fn parse_container_runtime(
    cgroup: &str,
    mountinfo: &str,
    docker_file: bool,
    podman_file: bool,
) -> Option<&'static str> {
    let cgroup = ascii_lower(cgroup);
    let mountinfo = ascii_lower(mountinfo);
    if podman_file || cgroup.contains("libpod") || mountinfo.contains("libpod") {
        return Some("Podman");
    }
    if docker_file
        || cgroup.contains("/docker/")
        || cgroup.contains("docker-")
        || cgroup.contains("docker.service")
    {
        return Some("Docker");
    }
    if mountinfo.contains("lxc") || cgroup.contains("lxc") {
        return Some("LXC/LXD");
    }
    None
}

/// Kubernetes marker from cgroup paths (`kubepods`), mountinfo, or the
/// `KUBERNETES_SERVICE_HOST` variable.
#[cfg(any(target_os = "linux", test))]
fn parse_kubernetes_marker(cgroup: &str, mountinfo: &str, service_env: bool) -> bool {
    if service_env {
        return true;
    }
    let cgroup = ascii_lower(cgroup);
    let mountinfo = ascii_lower(mountinfo);
    let has_marker = |needle: &str| cgroup.contains(needle) || mountinfo.contains(needle);
    has_marker("kubepods") || has_marker("kubelet") || has_marker("kubernetes")
}

/// Jupyter markers, matched by name only. A Jupyter server in a managed container may set only
/// `JUPYTER_SERVER_URL` / `JUPYTER_SERVER_ROOT` / `JUPYTER_PORT`, so those count alongside the
/// classic notebook markers. Marker values are never read, and `JUPYTER_TOKEN` is never touched.
#[cfg(any(target_os = "linux", test))]
fn jupyter_marker_present<F: Fn(&str) -> bool>(has: F) -> bool {
    const MARKERS: [&str; 5] = [
        "JUPYTER_RUNTIME_DIR",
        "JPY_PARENT_PID",
        "JUPYTER_SERVER_URL",
        "JUPYTER_SERVER_ROOT",
        "JUPYTER_PORT",
    ];
    MARKERS.iter().any(|name| has(name))
}

/// Independent detection signals gathered by `collect_limits` (or a test).
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Default)]
struct EnvSignals<'a> {
    wsl: Option<&'a str>,
    runtime: Option<&'a str>,
    kubernetes: bool,
    jupyter: bool,
    virt: Option<&'a str>,
    proc_readable: bool,
}

/// Cloud vendors are billed as VPS; everything else is a plain virtual machine.
#[cfg(any(target_os = "linux", test))]
fn is_cloud_vendor(vendor: &str) -> bool {
    matches!(
        vendor,
        "Amazon EC2" | "Google Compute Engine" | "DigitalOcean" | "Microsoft Azure"
    )
}

/// One `Environment` value such as `Docker / Kubernetes`, `WSL2 / Docker`,
/// `VPS (Amazon EC2)`, `Virtual Machine (KVM)`, `Physical`, or `N/A`.
#[cfg(any(target_os = "linux", test))]
fn detect_environment(signals: &EnvSignals) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if let Some(wsl) = signals.wsl {
        parts.push(wsl);
    }
    if let Some(runtime) = signals.runtime {
        parts.push(runtime);
    }
    if signals.kubernetes {
        parts.push("Kubernetes");
    }
    if signals.jupyter {
        parts.push("Jupyter");
    }
    if !parts.is_empty() {
        return parts.join(" / ");
    }
    if let Some(virt) = signals.virt {
        if is_cloud_vendor(virt) {
            return format!("VPS ({virt})");
        }
        return format!("Virtual Machine ({virt})");
    }
    if signals.proc_readable {
        "Physical".to_string()
    } else {
        "N/A".to_string()
    }
}

/// Everything `collect_limits` could read, and nothing it could not.
#[cfg(any(target_os = "linux", test))]
#[derive(Default, Debug)]
struct ResourceLimits {
    container: bool,
    cpu: Option<(u64, u64)>,
    cpu_usage: Option<String>,
    cpuset: Option<usize>,
    mem_limit: Option<u64>,
    mem_used: Option<u64>,
    swap_limit: Option<u64>,
    swap_used: Option<u64>,
    uid: Option<(u32, u32)>,
    user: Option<String>,
    no_new_privs: Option<bool>,
    gpu_accessible: Option<bool>,
    disk_quota: Option<String>,
}

/// What the host itself reports; the planner decides which labels to print.
#[cfg(any(target_os = "linux", test))]
struct HostView<'a> {
    cpu: &'a str,
    cpu_model: &'a str,
    cpu_usage: &'a str,
    gpu: &'a str,
    gpu_usage: &'a str,
    ram: &'a str,
    disk: &'a str,
    cores: usize,
    total_mem: u64,
    avail_cores: Option<usize>,
}

/// Binary units, one decimal, trailing `.0` trimmed: `536870912` -> `512 MiB`.
#[cfg(any(target_os = "linux", test))]
fn fmt_bytes_short(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    let text = format!("{value:.1}");
    let text = text.strip_suffix(".0").unwrap_or(&text);
    format!("{text} {}", UNITS[unit])
}

/// `used / limit (pct)` with the same binary units as `fmt_bytes_short`.
/// A zero limit never divides: the percentage is simply omitted.
#[cfg(any(target_os = "linux", test))]
fn fmt_mem_usage(used: u64, limit: u64) -> String {
    if limit == 0 {
        return format!("{} / {}", fmt_bytes_short(used), fmt_bytes_short(limit));
    }
    let pct = used as f64 / limit as f64 * 100.0;
    format!(
        "{} / {} ({pct:.1}%)",
        fmt_bytes_short(used),
        fmt_bytes_short(limit)
    )
}

/// CPU allocation from a quota pair and/or a cpuset, in whole vCPU hundredths
/// so no float rounding can drift the fixture.
#[cfg(any(target_os = "linux", test))]
fn fmt_cpu_limit(quota: Option<(u64, u64)>, cpuset: Option<usize>) -> Option<String> {
    if let Some((quota, period)) = quota {
        if period == 0 {
            return None;
        }
        let hundredths = (quota as u128)
            .saturating_mul(100)
            .saturating_add(period as u128 / 2)
            / period as u128;
        let mut hundredths = hundredths.min(u64::MAX as u128) as u64;
        let mut suffix = String::new();
        if let Some(cores) = cpuset {
            let cap = (cores as u64).saturating_mul(100);
            if cap < hundredths {
                hundredths = cap;
                suffix = format!(" ({cores} cores)");
            }
        }
        let value = {
            let whole = hundredths / 100;
            let rest = hundredths % 100;
            let tenths = rest / 10;
            if rest == 0 {
                format!("{whole} vCPU")
            } else if tenths * 10 == rest {
                format!("{whole}.{tenths} vCPU")
            } else {
                format!("{whole}.{rest:02} vCPU")
            }
        };
        return Some(format!("{value}{suffix}"));
    }
    if let Some(cores) = cpuset {
        return Some(format!("{cores} cores (cpuset)"));
    }
    None
}

/// Container CPU usage from a usage delta. With a quota the figure is a share
/// of the allocated vCPU (`50.0% of 0.15 vCPU`), otherwise of one core
/// (`7.5% of a core`). Integer maths only, one decimal.
#[cfg(any(target_os = "linux", test))]
fn fmt_container_cpu_usage(
    delta_usec: u64,
    elapsed_usec: u64,
    quota: Option<(u64, u64)>,
) -> Option<String> {
    if elapsed_usec == 0 {
        return None;
    }
    if let Some((quota, period)) = quota.filter(|(quota, period)| *quota > 0 && *period > 0) {
        let tenths = (delta_usec as u128)
            .saturating_mul(1000)
            .saturating_mul(period as u128)
            / (elapsed_usec as u128 * quota as u128);
        let tenths = u64::try_from(tenths).unwrap_or(u64::MAX);
        let limit = fmt_cpu_limit(Some((quota, period)), None)?;
        return Some(format!("{}.{}% of {limit}", tenths / 10, tenths % 10));
    }
    let tenths = (delta_usec as u128).saturating_mul(1000) / elapsed_usec as u128;
    let tenths = u64::try_from(tenths).unwrap_or(u64::MAX);
    Some(format!("{}.{}% of a core", tenths / 10, tenths % 10))
}

/// `User` value: `name (UID N)`, plus `, EUID M` when it differs.
#[cfg(any(target_os = "linux", test))]
fn user_row(limits: &ResourceLimits) -> Option<String> {
    let (real, effective) = limits.uid?;
    let label = match &limits.user {
        Some(name) => format!("{name} (UID {real})"),
        None => format!("UID {real}"),
    };
    if effective != real {
        return Some(format!("{label}, EUID {effective}"));
    }
    Some(label)
}

/// `Privileges` value: `root`, `Restricted (NoNewPrivs)`, or `Normal` inside a
/// container. Omitted everywhere else.
#[cfg(any(target_os = "linux", test))]
fn privilege_summary(limits: &ResourceLimits) -> Option<String> {
    if matches!(limits.uid, Some((_, 0))) {
        return Some("root".to_string());
    }
    if limits.no_new_privs == Some(true) {
        return Some("Restricted (NoNewPrivs)".to_string());
    }
    if limits.container {
        return Some("Normal".to_string());
    }
    None
}

/// The single owner of the CPU/GPU/memory/container row layout. A limit row is
/// printed only when the value is finite and smaller than the host value, so a
/// physical machine or a full VPS keeps exactly the rows it had before.
/// `Environment` is owned by `main()` and never emitted here.
#[cfg(any(target_os = "linux", test))]
fn resource_rows(host: &HostView, limits: &ResourceLimits) -> Vec<(&'static str, String)> {
    let mut rows: Vec<(&'static str, String)> = Vec::new();

    let quota_limited = limits.cpu.is_some_and(|(quota, period)| {
        period > 0 && (quota as u128) < (host.cores as u128) * (period as u128)
    });
    let cpuset_limited = limits.cpuset.is_some_and(|cores| cores < host.cores);

    if quota_limited || cpuset_limited {
        rows.push(("CPU", host.cpu_model.to_string()));
        let host_cpu = match host
            .avail_cores
            .filter(|avail| *avail > 0 && *avail < host.cores)
        {
            Some(avail) => format!(
                "{} vCPU [{avail} of {} CPUs available]",
                host.cores, host.cores
            ),
            None => format!("{} vCPU", host.cores),
        };
        rows.push(("Host CPU", host_cpu));
        if let Some(limit) = fmt_cpu_limit(limits.cpu, limits.cpuset) {
            rows.push(("CPU Limit", limit));
        }
    } else {
        rows.push(("CPU", host.cpu.to_string()));
    }

    let cpu_usage = if limits.container {
        limits
            .cpu_usage
            .clone()
            .unwrap_or_else(|| host.cpu_usage.to_string())
    } else {
        host.cpu_usage.to_string()
    };
    rows.push(("CPU Usage", cpu_usage));

    let gpu = match gpu_adapter_name(host.gpu) {
        Some(name) if limits.container && limits.gpu_accessible == Some(false) => {
            format!("{name} (no device access)")
        }
        Some(name) => name.to_string(),
        None if host.gpu == "None" => "None".to_string(),
        None => "N/A".to_string(),
    };
    rows.push(("GPU", gpu));
    rows.push(("GPU Usage", host.gpu_usage.to_string()));

    if let Some(limit) = limits.mem_limit.filter(|limit| *limit < host.total_mem) {
        rows.push(("Host RAM", fmt_bytes_short(host.total_mem)));
        let limit_text = match limits.mem_used {
            Some(used) => format!(
                "{} ({} free)",
                fmt_bytes_short(limit),
                fmt_bytes_short(limit.saturating_sub(used))
            ),
            None => fmt_bytes_short(limit),
        };
        rows.push(("RAM Limit", limit_text));
        if let Some(used) = limits.mem_used {
            rows.push(("RAM Usage", fmt_mem_usage(used, limit)));
        }
    } else {
        rows.push(("Memory", host.ram.to_string()));
    }

    if let Some(limit) = limits.swap_limit.filter(|limit| *limit > 0) {
        let text = match limits.swap_used {
            Some(used) => format!(
                "{} / {} ({:.1}%)",
                fmt_bytes_short(used),
                fmt_bytes_short(limit),
                used as f64 / limit as f64 * 100.0
            ),
            None => fmt_bytes_short(limit),
        };
        rows.push(("Swap", text));
    }

    rows.push(("Disk", host.disk.to_string()));

    if let Some(quota) = &limits.disk_quota {
        rows.push(("Disk Quota", quota.clone()));
    }
    if limits.container {
        if let Some(user) = user_row(limits) {
            rows.push(("User", user));
        }
    }
    if let Some(privileges) = privilege_summary(limits) {
        rows.push(("Privileges", privileges));
    }

    rows
}

// ── Container detection I/O (Linux only) ────────────────────────────────────

/// Whole file, trimmed; `None` when it is missing, unreadable, or blank.
#[cfg(target_os = "linux")]
fn read_trimmed(path: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

/// Joins a cgroup base directory, a relative path, and a file name.
#[cfg(target_os = "linux")]
fn cgroup_path(base: &str, rel: &str, name: &str) -> String {
    let mut path = std::path::PathBuf::from(base);
    if !rel.is_empty() {
        path.push(rel);
    }
    path.push(name);
    path.to_string_lossy().into_owned()
}

/// Reads one cgroup file from the v2 layout, then the v2 root, then each v1
/// controller directory. File existence alone decides which layout is live.
#[cfg(target_os = "linux")]
fn read_cgroup(
    v2_rel: Option<&str>,
    v1_dirs: &[&str],
    v1_rel: Option<&str>,
    name: &str,
) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(rel) = v2_rel {
        candidates.push(cgroup_path("/sys/fs/cgroup", rel, name));
    }
    if v2_rel.is_some_and(|rel| !rel.is_empty()) {
        candidates.push(cgroup_path("/sys/fs/cgroup", "", name));
    }
    if let Some(rel) = v1_rel {
        for dir in v1_dirs {
            candidates.push(cgroup_path(dir, rel, name));
        }
    }
    candidates
        .iter()
        .find_map(|path| read_trimmed(path.as_str()))
}

/// Whether the process can actually see a GPU device node.
#[cfg(target_os = "linux")]
fn gpu_device_present() -> bool {
    std::path::Path::new("/dev/nvidia0").exists()
        || std::fs::read_dir("/dev/dri")
            .ok()
            .and_then(|mut entries| entries.next())
            .is_some()
}

/// One cgroup-scoped CPU usage sample in microseconds, taken with the clock it
/// was read at. `None` when no cgroup counter is readable.
#[cfg(target_os = "linux")]
fn cgroup_cpu_sample() -> Option<(u64, std::time::Instant)> {
    let cgroup = read_trimmed("/proc/self/cgroup").unwrap_or_default();
    let v2_rel = parse_cgroup_v2_path(&cgroup);
    let v1_rel = parse_cgroup_v1_path(&cgroup, "cpu");

    let microseconds = read_cgroup(v2_rel.as_deref(), &[], None, "cpu.stat")
        .and_then(|text| parse_cpu_stat_usage(&text))
        .or_else(|| {
            read_cgroup(
                None,
                &["/sys/fs/cgroup/cpu,cpuacct", "/sys/fs/cgroup/cpuacct"],
                v1_rel.as_deref(),
                "cpuacct.usage",
            )
            .and_then(|text| parse_cpuacct_usage(&text))
        })?;
    Some((microseconds, std::time::Instant::now()))
}

/// The only I/O collector: reads about sixteen small files, spawns nothing,
/// and never unwraps. Missing data leaves the field `None`. It also returns the
/// `Environment` string (already `None` for `Physical`), because `main()` owns
/// that one row.
#[cfg(target_os = "linux")]
fn collect_limits() -> (ResourceLimits, Option<String>) {
    let mut limits = ResourceLimits::default();

    let cgroup_text = read_trimmed("/proc/self/cgroup");
    // The ~100 KB mountinfo is lowered once here; the parsers then borrow it
    // instead of each allocating its own copy.
    let mountinfo = read_trimmed("/proc/self/mountinfo")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let status = read_trimmed("/proc/self/status").unwrap_or_default();
    let kernel = read_trimmed("/proc/sys/kernel/osrelease").unwrap_or_default();
    let proc_version = read_trimmed("/proc/version").unwrap_or_default();
    let product = read_trimmed("/sys/class/dmi/id/product_name").unwrap_or_default();
    let vendor = read_trimmed("/sys/class/dmi/id/sys_vendor").unwrap_or_default();
    let cpuinfo = read_trimmed("/proc/cpuinfo").unwrap_or_default();

    let cgroup = cgroup_text.clone().unwrap_or_default();
    let v2_rel = parse_cgroup_v2_path(&cgroup);
    let v1_cpu_rel = parse_cgroup_v1_path(&cgroup, "cpu");
    let v1_mem_rel = parse_cgroup_v1_path(&cgroup, "memory");
    let v2 = v2_rel.as_deref();

    const CPU_DIRS: [&str; 2] = ["/sys/fs/cgroup/cpu", "/sys/fs/cgroup/cpu,cpuacct"];
    const MEM_DIRS: [&str; 1] = ["/sys/fs/cgroup/memory"];
    const CPUSET_DIRS: [&str; 1] = ["/sys/fs/cgroup/cpuset"];

    let cpu_v2 = read_cgroup(v2, &[], None, "cpu.max").and_then(|text| parse_cpu_max(&text));
    let cpu_v1 =
        read_cgroup(None, &CPU_DIRS, v1_cpu_rel.as_deref(), "cpu.cfs_quota_us").and_then(|quota| {
            let period = read_cgroup(None, &CPU_DIRS, v1_cpu_rel.as_deref(), "cpu.cfs_period_us")
                .unwrap_or_default();
            parse_cpu_quota_v1(&quota, &period)
        });
    limits.cpu = cpu_v2.or(cpu_v1);

    limits.cpuset = read_cgroup(
        v2,
        &CPUSET_DIRS,
        v1_cpu_rel.as_deref(),
        "cpuset.cpus.effective",
    )
    .or_else(|| read_cgroup(v2, &CPUSET_DIRS, v1_cpu_rel.as_deref(), "cpuset.cpus"))
    .and_then(|text| parse_cpuset_count(&text));

    limits.mem_limit = read_cgroup(v2, &MEM_DIRS, v1_mem_rel.as_deref(), "memory.max")
        .and_then(|text| parse_cgroup_limit_bytes(&text))
        .or_else(|| {
            read_cgroup(
                None,
                &MEM_DIRS,
                v1_mem_rel.as_deref(),
                "memory.limit_in_bytes",
            )
            .and_then(|text| parse_cgroup_limit_bytes(&text))
        });
    limits.mem_used = read_cgroup(v2, &MEM_DIRS, v1_mem_rel.as_deref(), "memory.current")
        .and_then(|text| parse_u64_field(&text))
        .or_else(|| {
            read_cgroup(
                None,
                &MEM_DIRS,
                v1_mem_rel.as_deref(),
                "memory.usage_in_bytes",
            )
            .and_then(|text| parse_u64_field(&text))
        });

    let swap_v1_limit = read_cgroup(
        None,
        &MEM_DIRS,
        v1_mem_rel.as_deref(),
        "memory.memsw.limit_in_bytes",
    )
    .and_then(|text| parse_cgroup_limit_bytes(&text))
    .and_then(|total| limits.mem_limit.map(|ram| total.saturating_sub(ram)))
    // Swap disabled (memsw == memory) leaves a zero, which is "no swap", not a
    // 0-byte swap device.
    .filter(|swap| *swap > 0);
    let swap_v1_used = read_cgroup(
        None,
        &MEM_DIRS,
        v1_mem_rel.as_deref(),
        "memory.memsw.usage_in_bytes",
    )
    .and_then(|text| parse_u64_field(&text))
    .and_then(|total| limits.mem_used.map(|ram| total.saturating_sub(ram)));

    limits.swap_limit = read_cgroup(v2, &MEM_DIRS, v1_mem_rel.as_deref(), "memory.swap.max")
        .and_then(|text| parse_cgroup_limit_bytes(&text))
        .or(swap_v1_limit);
    limits.swap_used = read_cgroup(v2, &MEM_DIRS, v1_mem_rel.as_deref(), "memory.swap.current")
        .and_then(|text| parse_u64_field(&text))
        .or(swap_v1_used);

    limits.uid = parse_proc_uid(&status);
    limits.no_new_privs = parse_no_new_privs(&status);
    limits.user = env::var("USER")
        .ok()
        .or_else(|| env::var("LOGNAME").ok())
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());

    let docker_file = std::path::Path::new("/.dockerenv").exists();
    let podman_file = std::path::Path::new("/run/.containerenv").exists();
    let kubernetes_env = env::var_os("KUBERNETES_SERVICE_HOST").is_some();
    let jupyter = jupyter_marker_present(|name| env::var_os(name).is_some());

    let wsl = parse_wsl_marker(&kernel).or_else(|| parse_wsl_marker(&proc_version));
    let runtime = parse_container_runtime(&cgroup, &mountinfo, docker_file, podman_file);
    let kubernetes = parse_kubernetes_marker(&cgroup, &mountinfo, kubernetes_env);
    let virt = parse_virt_vendor(&product, &vendor, &cpuinfo);

    limits.container = runtime.is_some() || kubernetes;
    limits.gpu_accessible = if limits.container {
        Some(gpu_device_present())
    } else {
        None
    };

    let environment = detect_environment(&EnvSignals {
        wsl,
        runtime,
        kubernetes,
        jupyter,
        virt,
        proc_readable: cgroup_text.is_some(),
    });
    let environment = if environment == "Physical" {
        None
    } else {
        Some(environment)
    };

    (limits, environment)
}

// ── Logo art ────────────────────────────────────────────────────────────────
//
// The wordmark is stored as one glyph cell per letter rather than as six
// pre-joined strings. Every row of a cell is the same width, so composing the
// wordmark can never produce a ragged edge or a drifting gutter -- the class of
// alignment bug that hand-typed block art is prone to is structurally
// impossible here.

/// Left margin for the art, matching the single leading space on the info rows.
const LOGO_PAD: &str = " ";
/// Blank columns inserted between adjacent letters.
const LOGO_GUTTER: &str = " ";

/// "ANGKOR" in the ANSI Shadow style, 6 rows tall.
const LOGO_FULL: [[&str; 6]; 6] = [
    // A (8 cols)
    [
        " █████╗ ",
        "██╔══██╗",
        "███████║",
        "██╔══██║",
        "██║  ██║",
        "╚═╝  ╚═╝",
    ],
    // N (10 cols)
    [
        "███╗   ██╗",
        "████╗  ██║",
        "██╔██╗ ██║",
        "██║╚██╗██║",
        "██║ ╚████║",
        "╚═╝  ╚═══╝",
    ],
    // G (9 cols)
    [
        " ██████╗ ",
        "██╔════╝ ",
        "██║  ███╗",
        "██║   ██║",
        "╚██████╔╝",
        " ╚═════╝ ",
    ],
    // K (8 cols)
    [
        "██╗  ██╗",
        "██║ ██╔╝",
        "█████╔╝ ",
        "██╔═██╗ ",
        "██║  ██╗",
        "╚═╝  ╚═╝",
    ],
    // O (9 cols)
    [
        " ██████╗ ",
        "██╔═══██╗",
        "██║   ██║",
        "██║   ██║",
        "╚██████╔╝",
        " ╚═════╝ ",
    ],
    // R (8 cols)
    [
        "██████╗ ",
        "██╔══██╗",
        "██████╔╝",
        "██╔══██╗",
        "██║  ██║",
        "╚═╝  ╚═╝",
    ],
];

/// "ANGKOR" at 3 rows tall, for terminals too narrow for the full art.
const LOGO_COMPACT: [[&str; 3]; 6] = [
    ["╔═╗", "╠═╣", "╩ ╩"], // A
    ["╔╗╔", "║║║", "╝╚╝"], // N
    ["╔═╗", "║ ╦", "╚═╝"], // G
    ["╦╔═", "╠╩╗", "╩ ╩"], // K
    ["╔═╗", "║ ║", "╚═╝"], // O
    ["╦═╗", "╠╦╝", "╩╚═"], // R
];

/// Joins one row across every letter cell into a single display line.
fn compose_logo_row<const N: usize>(letters: &[[&str; N]; 6], row: usize) -> String {
    let cells: Vec<&str> = letters.iter().map(|l| l[row]).collect();
    format!("{}{}", LOGO_PAD, cells.join(LOGO_GUTTER))
}

/// Total columns the art occupies, including the left margin.
fn logo_width<const N: usize>(letters: &[[&str; N]; 6]) -> usize {
    LOGO_PAD.chars().count()
        + letters.iter().map(|l| l[0].chars().count()).sum::<usize>()
        + LOGO_GUTTER.chars().count() * (letters.len() - 1)
}

// ── Color ───────────────────────────────────────────────────────────────────

/// Endpoints of the vertical gradient, top row to bottom row. Each platform
/// keeps its own hue family so the banner still feels native, but the ramp is
/// always light-to-deep so the block letters read as lit from above.
fn gradient_anchors() -> ((u8, u8, u8), (u8, u8, u8)) {
    if cfg!(target_os = "windows") {
        ((0x8B, 0xF7, 0xC5), (0x06, 0x84, 0xA5))
    } else if cfg!(target_os = "macos") {
        ((0xF4, 0xF6, 0xF8), (0x1C, 0xA9, 0xC9))
    } else {
        ((0xFF, 0xE0, 0x66), (0xD1, 0x2A, 0x5E))
    }
}

/// 16-color approximation of the same ramp, used when 24-bit color is unavailable.
fn logo_gradient() -> [Color; 6] {
    if cfg!(target_os = "windows") {
        [
            Color::BrightGreen,
            Color::BrightGreen,
            Color::BrightCyan,
            Color::BrightCyan,
            Color::Cyan,
            Color::Cyan,
        ]
    } else if cfg!(target_os = "macos") {
        [
            Color::BrightWhite,
            Color::BrightWhite,
            Color::White,
            Color::BrightCyan,
            Color::Cyan,
            Color::Cyan,
        ]
    } else {
        [
            Color::BrightYellow,
            Color::BrightYellow,
            Color::Yellow,
            Color::BrightRed,
            Color::Red,
            Color::Magenta,
        ]
    }
}

fn accent_color() -> Color {
    logo_gradient()[0]
}

/// Conservative 24-bit color detection: only terminals known to support
/// truecolor opt in, everything else falls back to the 16-color ramp.
fn supports_truecolor() -> bool {
    let colorterm = env::var("COLORTERM")
        .unwrap_or_default()
        .to_ascii_lowercase();
    if colorterm.contains("truecolor") || colorterm.contains("24bit") {
        return true;
    }
    // Windows Terminal does not set COLORTERM but is 24-bit capable.
    if env::var_os("WT_SESSION").is_some() {
        return true;
    }
    let term_program = env::var("TERM_PROGRAM").unwrap_or_default();
    if matches!(
        term_program.as_str(),
        "vscode" | "iTerm.app" | "WezTerm" | "Hyper" | "ghostty" | "Tabby"
    ) {
        return true;
    }
    let term = env::var("TERM").unwrap_or_default();
    term.contains("kitty") || term.contains("direct")
}

/// Color for row `row` of `rows`, interpolated along the gradient.
fn logo_row_color(row: usize, rows: usize, truecolor: bool) -> Color {
    let span = rows.saturating_sub(1);
    if truecolor {
        let (from, to) = gradient_anchors();
        let t = if span == 0 {
            0.0
        } else {
            row as f32 / span as f32
        };
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Color::TrueColor {
            r: mix(from.0, to.0),
            g: mix(from.1, to.1),
            b: mix(from.2, to.2),
        }
    } else {
        let palette = logo_gradient();
        // Spread `rows` rows across the palette instead of indexing by row, so
        // the 3-row art still walks the whole ramp.
        let idx = (row * (palette.len() - 1)).checked_div(span).unwrap_or(0);
        palette[idx]
    }
}

// ── Layout ──────────────────────────────────────────────────────────────────

/// Usable terminal columns. Falls back to 80 when output is piped or the size
/// cannot be determined.
fn term_width() -> usize {
    terminal_size()
        .map(|(Width(w), _)| w as usize)
        .filter(|w| *w > 0)
        .unwrap_or(80)
}

/// Greedy word wrap to `width` columns.
fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word.chars().count() <= width {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Tagline as one line when it fits, otherwise split into its logical parts
/// and wrapped.
fn tagline_lines(inner: usize) -> Vec<String> {
    let version = format!("AngkorFetch v{}", env!("CARGO_PKG_VERSION"));
    let single = format!(
        "{}  •  Fast Cross-Platform System Fetch  •  by AMSDev",
        version
    );
    if single.chars().count() <= inner {
        return vec![single];
    }
    ["Fast Cross-Platform System Fetch", "by AMSDev"]
        .iter()
        .fold(wrap_text(&version, inner), |mut acc, part| {
            acc.extend(wrap_text(part, inner));
            acc
        })
}

/// Prints a box sized to fit `lines` exactly, so it never misaligns no matter
/// how long the version string or text gets.
fn print_boxed(lines: &[String], color: Color) {
    let width = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let rule = "═".repeat(width + 2);
    println!("{}", format!("╔{}╗", rule).color(color));
    for line in lines {
        let pad = width - line.chars().count();
        println!(
            "{}",
            format!("║ {}{} ║", line, " ".repeat(pad)).color(color)
        );
    }
    println!("{}", format!("╚{}╝", rule).color(color));
}

/// How much of the wordmark fits in `width` columns.
#[derive(Debug, PartialEq, Eq)]
enum LogoTier {
    Full,
    Compact,
    None,
}

fn logo_tier(width: usize) -> LogoTier {
    if width >= logo_width(&LOGO_FULL) {
        LogoTier::Full
    } else if width >= logo_width(&LOGO_COMPACT) {
        LogoTier::Compact
    } else {
        LogoTier::None
    }
}

fn print_logo_banner() {
    let width = term_width();
    let truecolor = supports_truecolor();

    println!();
    match logo_tier(width) {
        LogoTier::Full => {
            for row in 0..6 {
                let line = compose_logo_row(&LOGO_FULL, row);
                println!("{}", line.color(logo_row_color(row, 6, truecolor)));
            }
            println!();
        }
        LogoTier::Compact => {
            for row in 0..3 {
                let line = compose_logo_row(&LOGO_COMPACT, row);
                println!("{}", line.color(logo_row_color(row, 3, truecolor)));
            }
            println!();
        }
        LogoTier::None => {}
    }

    let color = accent_color();
    // Box chrome costs 4 columns: "║ " + content + " ║".
    let inner = width.saturating_sub(4);
    if inner >= 16 {
        print_boxed(&tagline_lines(inner), color);
    } else {
        let version = format!("AngkorFetch v{}", env!("CARGO_PKG_VERSION"));
        println!("{}", version.color(color).bold());
    }
}

fn print_hardware_info(sys: &System) {
    print_logo_banner();
    println!();

    #[cfg(windows)]
    let win_hw = WindowsHwData::fetch();

    let serial = {
        #[cfg(windows)]
        {
            win_hw.serial.clone().unwrap_or_else(get_serial)
        }
        #[cfg(not(windows))]
        {
            get_serial()
        }
    };

    let ram_details = {
        #[cfg(windows)]
        {
            let ty = win_hw.ram_type.clone().unwrap_or_else(get_ram_type);
            let speed = win_hw.ram_speed.or_else(get_ram_speed_mhz);
            let vendor = win_hw
                .ram_vendor
                .clone()
                .unwrap_or_else(get_ram_manufacturer);
            let base = match speed {
                Some(mhz) if mhz > 0 => format!("{} @ {} MHz", ty, mhz),
                _ => ty,
            };
            if vendor.is_empty() {
                base
            } else {
                format!("{} ({})", base, vendor)
            }
        }
        #[cfg(not(windows))]
        {
            get_ram_details()
        }
    };

    let disk_model = {
        #[cfg(windows)]
        {
            win_hw.disk_model.clone().unwrap_or_else(get_disk_model)
        }
        #[cfg(not(windows))]
        {
            get_disk_model()
        }
    };

    let disk_type = {
        #[cfg(windows)]
        {
            if let (Some(m), Some(b)) = (&win_hw.disk_model, &win_hw.disk_bus) {
                parse_disk_support_from_strings(m, b)
            } else {
                get_disk_support()
            }
        }
        #[cfg(not(windows))]
        {
            get_disk_support()
        }
    };

    let ports = {
        #[cfg(windows)]
        {
            if win_hw.usb > 0 || win_hw.video > 0 || win_hw.audio > 0 {
                parse_ports(win_hw.usb, win_hw.video, win_hw.audio)
            } else {
                get_ports()
            }
        }
        #[cfg(not(windows))]
        {
            get_ports()
        }
    };

    let battery = {
        #[cfg(windows)]
        {
            let mut bat_pct = 0u8;
            let mut bat_ac = 1u8;
            unsafe {
                let mut status: SYSTEM_POWER_STATUS = std::mem::zeroed();
                if GetSystemPowerStatus(&mut status) != 0 {
                    bat_pct = status.battery_life_percent;
                    bat_ac = status.ac_line_status;
                }
            }
            if bat_pct > 0 || bat_ac != 1 {
                let s = match bat_ac {
                    0 => "Discharging",
                    1 => "AC",
                    _ => "N/A",
                };
                let health = match (win_hw.bat_static, win_hw.bat_full) {
                    (Some(d), Some(f)) if d > 0.0 => Some((f / d * 100.0).round() as u32),
                    _ => None,
                };
                match health {
                    Some(h) => format!("{}% [{}] - Health {}%", bat_pct, s, h),
                    None => format!("{}% [{}]", bat_pct, s),
                }
            } else {
                "AC (No Battery)".to_string()
            }
        }
        #[cfg(not(windows))]
        {
            get_battery()
        }
    };

    let entries: Vec<(&str, String)> = vec![
        ("Motherboard", get_motherboard()),
        ("BIOS", get_bios()),
        ("Serial", serial),
        ("CPU", get_cpu_info(sys)),
        ("GPU", get_gpu()),
        ("Memory", get_memory(sys)),
        ("RAM", ram_details),
        ("Disk", get_disk()),
        ("Disk Model", disk_model),
        ("Disk Type", disk_type),
        ("Display", get_display()),
        ("Ports", ports),
        ("WiFi", get_wifi()),
        ("Battery", battery),
    ];

    #[cfg(target_os = "linux")]
    let entries = {
        let mut entries = entries;
        let (_, environment) = collect_limits();
        if let Some(environment) = environment {
            entries.insert(3, ("Environment", environment));
        }
        entries
    };

    let max_label = entries.iter().map(|(l, _)| l.len()).max().unwrap_or(0);
    let dot_colors = [
        Color::BrightCyan,
        Color::BrightMagenta,
        Color::BrightBlue,
        Color::BrightYellow,
        Color::BrightGreen,
        Color::BrightRed,
        Color::Cyan,
        Color::Magenta,
        Color::Blue,
        Color::Yellow,
        Color::Green,
        Color::Red,
        Color::BrightWhite,
    ];

    for (i, (label, value)) in entries.iter().enumerate() {
        let dot = "●".color(dot_colors[i % dot_colors.len()]);
        let padded = format!("{:width$}", label, width = max_label);
        let sep = " ❯".bright_black();
        println!(
            " {} {} {} {}",
            dot,
            padded.cyan().bold(),
            sep,
            value.white()
        );
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let prog = args.first().map(|s| s.as_str()).unwrap_or("angkorfetch");

    if args.iter().any(|a| a == "--help" || a == "-h" || a == "/?") {
        print_help(prog);
        return;
    }
    if args.iter().any(|a| a == "--version" || a == "-v") {
        print_logo_banner();
        return;
    }

    let mut sys = System::new_with_specifics(
        RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::everything())
            .with_memory(MemoryRefreshKind::everything()),
    );
    sys.refresh_cpu_specifics(CpuRefreshKind::everything());
    sys.refresh_memory_specifics(MemoryRefreshKind::everything());
    #[cfg(target_os = "linux")]
    let cpu_sample_before = cgroup_cpu_sample();
    sleep(Duration::from_millis(200));
    sys.refresh_cpu_specifics(CpuRefreshKind::everything());
    #[cfg(target_os = "linux")]
    let cpu_sample_after = cgroup_cpu_sample();

    if args.iter().any(|a| a == "--hinfo" || a == "--hard") {
        print_hardware_info(&sys);
        return;
    }

    let os = get_os_name(&get_arch());
    let hostname = get_host();
    let model = get_model();
    let uptime = get_uptime();
    let cpu_info = get_cpu_info(&sys);
    let cpu_usage = format!("{:.1}%", sys.global_cpu_usage());
    let gpu = get_gpu();
    let gpu_usage = get_gpu_usage();
    let memory = get_memory(&sys);
    let disk = get_disk();
    let display = get_display();
    let shell = get_shell();
    let terminal = get_terminal();
    let de = get_de();
    let packages = get_packages();
    let battery = get_battery();
    let ip = get_ip();

    print_logo_banner();
    println!();

    #[cfg(target_os = "linux")]
    let (mut limits, environment) = collect_limits();

    #[cfg(target_os = "linux")]
    if let (true, Some((start_usec, start_at)), Some((end_usec, end_at))) =
        (limits.container, cpu_sample_before, cpu_sample_after)
    {
        let delta = end_usec.saturating_sub(start_usec);
        let elapsed = u64::try_from(end_at.saturating_duration_since(start_at).as_micros())
            .unwrap_or(u64::MAX);
        limits.cpu_usage = fmt_container_cpu_usage(delta, elapsed, limits.cpu);
    }

    #[cfg(target_os = "linux")]
    let cpu_model = sys
        .cpus()
        .first()
        .map(|cpu| fmt_cpu_brand(cpu.brand().trim()))
        .unwrap_or_else(|| "N/A".to_string());

    let mut entries: Vec<(&'static str, String)> = vec![("OS", os)];

    #[cfg(target_os = "linux")]
    if let Some(environment) = environment {
        entries.push(("Environment", environment));
    }

    entries.extend([("Host", hostname), ("Model", model), ("Uptime", uptime)]);

    #[cfg(target_os = "linux")]
    entries.extend(resource_rows(
        &HostView {
            cpu: &cpu_info,
            cpu_model: &cpu_model,
            cpu_usage: &cpu_usage,
            gpu: &gpu,
            gpu_usage: &gpu_usage,
            ram: &memory,
            disk: &disk,
            cores: sys.cpus().len(),
            total_mem: sys.total_memory(),
            avail_cores: std::thread::available_parallelism().ok().map(|n| n.get()),
        },
        &limits,
    ));

    #[cfg(not(target_os = "linux"))]
    entries.extend([
        ("CPU", cpu_info),
        ("CPU Usage", cpu_usage),
        ("GPU", gpu),
        ("GPU Usage", gpu_usage),
        ("Memory", memory),
        ("Disk", disk),
    ]);

    entries.extend([
        ("Display", display),
        ("Shell", shell),
        ("Terminal", terminal),
        ("DE", de),
        ("Packages", packages),
        ("Battery", battery),
        ("Local IP", ip),
    ]);

    let max_label = entries.iter().map(|(l, _)| l.len()).max().unwrap_or(0);
    let dot_colors = [
        Color::BrightCyan,
        Color::BrightMagenta,
        Color::BrightBlue,
        Color::BrightYellow,
        Color::BrightGreen,
        Color::BrightRed,
        Color::Cyan,
        Color::Magenta,
        Color::Blue,
        Color::Yellow,
        Color::Green,
        Color::Red,
        Color::BrightWhite,
    ];

    for (i, (label, value)) in entries.iter().enumerate() {
        let dot = "●".color(dot_colors[i % dot_colors.len()]);
        let padded = format!("{:width$}", label, width = max_label);
        let sep = " ❯".bright_black();
        println!(
            " {} {} {} {}",
            dot,
            padded.cyan().bold(),
            sep,
            value.white()
        );
    }
    println!();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_rectangular<const N: usize>(letters: &[[&str; N]; 6], label: &str) {
        for (i, cell) in letters.iter().enumerate() {
            let expected = cell[0].chars().count();
            for (row, line) in cell.iter().enumerate() {
                assert_eq!(
                    line.chars().count(),
                    expected,
                    "{label} letter {i} row {row} ({line:?}) is not {expected} cols wide"
                );
            }
        }
    }

    /// Every row of a letter cell must be the same width, otherwise the gutter
    /// between letters drifts and the wordmark shears.
    #[test]
    fn glyph_cells_are_rectangular() {
        assert_rectangular(&LOGO_FULL, "full");
        assert_rectangular(&LOGO_COMPACT, "compact");
    }

    #[test]
    fn composed_rows_all_share_one_width() {
        let expected = logo_width(&LOGO_FULL);
        for row in 0..6 {
            assert_eq!(
                compose_logo_row(&LOGO_FULL, row).chars().count(),
                expected,
                "full row {row}"
            );
        }

        let expected = logo_width(&LOGO_COMPACT);
        for row in 0..3 {
            assert_eq!(
                compose_logo_row(&LOGO_COMPACT, row).chars().count(),
                expected,
                "compact row {row}"
            );
        }
    }

    #[test]
    fn tiers_step_down_with_available_width() {
        let full = logo_width(&LOGO_FULL);
        let compact = logo_width(&LOGO_COMPACT);
        assert!(compact < full);

        assert_eq!(logo_tier(full + 40), LogoTier::Full);
        assert_eq!(logo_tier(full), LogoTier::Full);
        assert_eq!(logo_tier(full - 1), LogoTier::Compact);
        assert_eq!(logo_tier(compact), LogoTier::Compact);
        assert_eq!(logo_tier(compact - 1), LogoTier::None);
        assert_eq!(logo_tier(0), LogoTier::None);
    }

    #[test]
    fn tagline_stays_inside_the_box() {
        for inner in 16..=120 {
            let lines = tagline_lines(inner);
            assert!(!lines.is_empty(), "inner={inner} produced no lines");
            for line in lines {
                assert!(
                    line.chars().count() <= inner,
                    "inner={inner} overflowed with {line:?}"
                );
            }
        }
    }

    #[test]
    fn tagline_is_a_single_line_when_it_fits() {
        let one_line = tagline_lines(120);
        assert_eq!(one_line.len(), 1);
        assert!(one_line[0].contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn wrap_text_respects_width() {
        assert_eq!(wrap_text("a bb ccc", 6), vec!["a bb", "ccc"]);
        assert_eq!(wrap_text("one", 10), vec!["one"]);
        assert!(wrap_text("   ", 10).is_empty());
    }

    /// The gradient must terminate exactly on both anchors so the ramp reads as
    /// a deliberate light-to-deep fade rather than an arbitrary slice of it.
    #[test]
    fn truecolor_gradient_spans_both_anchors() {
        let (from, to) = gradient_anchors();
        let expect = |c: (u8, u8, u8)| Color::TrueColor {
            r: c.0,
            g: c.1,
            b: c.2,
        };
        assert_eq!(logo_row_color(0, 6, true), expect(from));
        assert_eq!(logo_row_color(5, 6, true), expect(to));
        assert_eq!(logo_row_color(0, 3, true), expect(from));
        assert_eq!(logo_row_color(2, 3, true), expect(to));
    }

    #[test]
    fn fallback_gradient_spans_the_palette() {
        let palette = logo_gradient();
        let last = palette.len() - 1;
        assert_eq!(logo_row_color(0, 6, false), palette[0]);
        assert_eq!(logo_row_color(5, 6, false), palette[last]);
        assert_eq!(logo_row_color(0, 3, false), palette[0]);
        assert_eq!(logo_row_color(2, 3, false), palette[last]);
    }

    /// A single row must not divide by zero or index out of bounds.
    #[test]
    fn single_row_gradient_is_safe() {
        let (from, _) = gradient_anchors();
        assert_eq!(
            logo_row_color(0, 1, true),
            Color::TrueColor {
                r: from.0,
                g: from.1,
                b: from.2
            }
        );
        assert_eq!(logo_row_color(0, 1, false), logo_gradient()[0]);
    }

    #[test]
    fn test_parse_wifi_windows() {
        let sample = "\
    Name                   : Wi-Fi\n\
    State                  : connected\n\
    SSID                   : TP-Link_58AC_5G\n\
    Signal                 : 85%\n";
        assert_eq!(parse_wifi_windows(sample), "TP-Link_58AC_5G (85%)");

        let disconnected = "There is no wireless interface on the system.";
        assert_eq!(parse_wifi_windows(disconnected), "None");
    }

    #[test]
    fn test_parse_linux_battery() {
        let res = parse_linux_battery("85", "Discharging", Some("50000000"), Some("45000000"));
        assert_eq!(res, "85% [Discharging] - Health 90%");

        let res_no_design = parse_linux_battery("99", "Charging", None, None);
        assert_eq!(res_no_design, "99% [Charging]");
    }

    #[test]
    fn test_parse_macos_battery() {
        assert_eq!(
            parse_macos_battery(Some("Now drawing from 'Battery Power' - 78%"), Some("154")),
            "Now drawing from 'Battery Power' - 78% - 154 cycles"
        );
        assert_eq!(parse_macos_battery(None, None), "AC (No Battery)");
    }

    #[test]
    fn test_parse_disk_support_from_strings() {
        assert_eq!(
            parse_disk_support_from_strings("Samsung NVMe 970", "NVMe"),
            "NVMe SSD"
        );
        assert_eq!(
            parse_disk_support_from_strings("Crucial SSD MX500", "SATA"),
            "SATA SSD"
        );
        assert_eq!(
            parse_disk_support_from_strings("WDC WD10EZEX HDD", "SATA"),
            "HDD"
        );
        assert_eq!(
            parse_disk_support_from_strings("Generic USB Drive", "USB"),
            "N/A"
        );
    }

    #[test]
    fn test_parse_ports() {
        assert_eq!(parse_ports(4, 2, 1), "USB x4, Video Out x2, Audio x1");
        assert_eq!(parse_ports(0, 0, 0), "N/A");
    }

    #[test]
    fn test_parse_package_count() {
        let sample = "pkg1\npkg2\npkg3\n";
        assert_eq!(parse_package_count(sample, 0), 3);
        assert_eq!(parse_package_count(sample, 1), 2);
    }

    #[test]
    fn test_validate_version_tag() {
        assert!(validate_version_tag("v1.1.2", "1.1.2"));
        assert!(validate_version_tag("1.1.2", "1.1.2"));
        assert!(!validate_version_tag("v1.1.2", "1.1.1"));
    }

    // ── Container & cgroup parsers ──

    #[test]
    fn test_parse_cgroup_v2_path() {
        assert_eq!(
            parse_cgroup_v2_path("0::/docker/3f2b1c\n"),
            Some("docker/3f2b1c".to_string())
        );
        assert_eq!(parse_cgroup_v2_path("0::/\n"), Some(String::new()));
        assert_eq!(parse_cgroup_v2_path("1:name=systemd:/x\n"), None);
    }

    #[test]
    fn test_parse_cgroup_v1_path() {
        let sample = "12:cpuset:/d\n4:cpu,cpuacct:/docker/3f2b1c\n6:memory:/d\n";
        assert_eq!(
            parse_cgroup_v1_path(sample, "cpu"),
            Some("docker/3f2b1c".to_string())
        );
        assert_eq!(parse_cgroup_v1_path(sample, "swap"), None);
    }

    #[test]
    fn test_parse_cpu_max_reads_quota_and_period() {
        assert_eq!(parse_cpu_max("15000 100000"), Some((15_000, 100_000)));
        assert_eq!(parse_cpu_max("15000 100000\n"), Some((15_000, 100_000)));
    }

    #[test]
    fn test_parse_cpu_max_treats_max_as_unlimited() {
        assert_eq!(parse_cpu_max("max 100000"), None);
        assert_eq!(parse_cpu_max("15000 0"), None);
        assert_eq!(parse_cpu_max(""), None);
        assert_eq!(parse_cpu_max("15000"), None);
    }

    #[test]
    fn test_parse_cpu_quota_v1_defaults_period_and_rejects_unlimited() {
        assert_eq!(parse_cpu_quota_v1("-1", "100000"), None);
        assert_eq!(parse_cpu_quota_v1("50000", ""), Some((50_000, 100_000)));
        assert_eq!(parse_cpu_quota_v1("50000", "0"), Some((50_000, 100_000)));
    }

    #[test]
    fn test_parse_cpu_stat_usage_reads_usage_usec() {
        let sample = "usage_usec 1234567\nuser_usec 1000000\nsystem_usec 234567\n";
        assert_eq!(parse_cpu_stat_usage(sample), Some(1_234_567));
        assert_eq!(parse_cpu_stat_usage("max 1\n"), None);
        assert_eq!(parse_cpu_stat_usage(""), None);
    }

    #[test]
    fn test_parse_cpuacct_usage_converts_nanoseconds() {
        assert_eq!(parse_cpuacct_usage("1500000000"), Some(1_500_000));
        assert_eq!(parse_cpuacct_usage("999\n"), Some(0));
        assert_eq!(parse_cpuacct_usage("max"), None);
        assert_eq!(parse_cpuacct_usage(""), None);
    }

    #[test]
    fn test_parse_cpuset_count_expands_ranges() {
        assert_eq!(parse_cpuset_count("0-3,8-9"), Some(6));
        assert_eq!(parse_cpuset_count("0-3,8"), Some(5));
        assert_eq!(parse_cpuset_count("0"), Some(1));
        assert_eq!(parse_cpuset_count("0-0"), Some(1));
    }

    #[test]
    fn test_parse_cpuset_count_rejects_garbage() {
        assert_eq!(parse_cpuset_count(""), None);
        assert_eq!(parse_cpuset_count("a-b"), None);
        assert_eq!(parse_cpuset_count("3-1"), None);
        assert_eq!(parse_cpuset_count("0,,1"), None);
        assert_eq!(parse_cpuset_count("0-18446744073709551615"), None);
    }

    #[test]
    fn test_parse_cgroup_limit_bytes_rejects_max_and_v1_sentinel() {
        assert_eq!(parse_cgroup_limit_bytes("max"), None);
        assert_eq!(parse_cgroup_limit_bytes("9223372036854771712"), None);
        assert_eq!(parse_cgroup_limit_bytes("0"), None);
        assert_eq!(parse_cgroup_limit_bytes(""), None);
        assert_eq!(parse_cgroup_limit_bytes("not a number"), None);
    }

    #[test]
    fn test_parse_cgroup_limit_bytes_accepts_plain_values() {
        assert_eq!(parse_cgroup_limit_bytes("536870912"), Some(536_870_912));
        assert_eq!(parse_cgroup_limit_bytes(" 536870912\n"), Some(536_870_912));
    }

    #[test]
    fn test_parse_u64_field_rejects_text() {
        assert_eq!(parse_u64_field("185069568"), Some(185_069_568));
        assert_eq!(parse_u64_field("max"), None);
        assert_eq!(parse_u64_field(""), None);
    }

    #[test]
    fn test_parse_proc_uid_reads_real_and_effective() {
        assert_eq!(
            parse_proc_uid("Uid:\t1000\t1001\t1000\t1000\n"),
            Some((1000, 1001))
        );
        assert_eq!(parse_proc_uid(""), None);
        assert_eq!(parse_proc_uid("Gid:\t1000\t1000\n"), None);
    }

    #[test]
    fn test_parse_no_new_privs_reads_flag() {
        assert_eq!(parse_no_new_privs("NoNewPrivs:\t1\n"), Some(true));
        assert_eq!(parse_no_new_privs("NoNewPrivs:\t0\n"), Some(false));
        assert_eq!(parse_no_new_privs("\t0"), None);
        assert_eq!(parse_no_new_privs(""), None);
    }

    #[test]
    fn test_parse_wsl_marker_distinguishes_v1_and_v2() {
        assert_eq!(
            parse_wsl_marker("5.15.153.1-microsoft-standard-WSL2"),
            Some("WSL2")
        );
        assert_eq!(parse_wsl_marker("4.4.0-19041-Microsoft"), Some("WSL"));
        assert_eq!(parse_wsl_marker("6.8.0"), None);
    }

    #[test]
    fn test_parse_virt_vendor_names_hypervisor_and_cloud() {
        assert_eq!(parse_virt_vendor("KVM", "", ""), Some("KVM"));
        assert_eq!(
            parse_virt_vendor("VirtualBox", "innotek", ""),
            Some("VirtualBox")
        );
        assert_eq!(
            parse_virt_vendor("", "Amazon EC2", " hypervisor"),
            Some("Amazon EC2")
        );
        assert_eq!(
            parse_virt_vendor(
                "Virtual Machine",
                "Microsoft Corporation",
                "flags\t\t: fpu vme hypervisor"
            ),
            Some("Hyper-V")
        );
        assert_eq!(
            parse_virt_vendor("", "", "flags\t\t: fpu vme hypervisor"),
            Some("Hypervisor")
        );
        assert_eq!(parse_virt_vendor("Precision 5570", "Dell Inc.", ""), None);
    }

    #[test]
    fn test_parse_virt_vendor_microsoft_guests_and_surfaces() {
        // arm64 Azure/Hyper-V guests: product_name/vendor pair, no cpuinfo flag.
        assert_eq!(
            parse_virt_vendor("Virtual Machine", "Microsoft Corporation", ""),
            Some("Hyper-V")
        );
        // A bare-metal Surface reports the same vendor but a real product name.
        assert_eq!(
            parse_virt_vendor("Surface Laptop", "Microsoft Corporation", ""),
            None
        );
        // x86 guests also carry the cpuid flag.
        assert_eq!(
            parse_virt_vendor(
                "Virtual Machine",
                "Microsoft Corporation",
                "flags\t\t: fpu vme hypervisor"
            ),
            Some("Hyper-V")
        );
        assert_eq!(
            parse_virt_vendor("", "Microsoft Corporation", "flags\t\t: fpu vme hypervisor"),
            Some("Hyper-V")
        );
        // Unrecognised vendor plus the flag is a generic hypervisor.
        assert_eq!(
            parse_virt_vendor("", "", "flags\t\t: fpu vme hypervisor"),
            Some("Hypervisor")
        );
    }

    #[test]
    fn test_detect_environment_labels_cloud_and_hypervisors() {
        let cloud = EnvSignals {
            virt: Some("Amazon EC2"),
            proc_readable: true,
            ..EnvSignals::default()
        };
        assert_eq!(detect_environment(&cloud), "VPS (Amazon EC2)");

        for vendor in ["Google Compute Engine", "DigitalOcean", "Microsoft Azure"] {
            let signals = EnvSignals {
                virt: Some(vendor),
                proc_readable: true,
                ..EnvSignals::default()
            };
            assert_eq!(
                detect_environment(&signals),
                format!("VPS ({vendor})"),
                "{vendor}"
            );
        }

        let hypervisor = EnvSignals {
            virt: Some("Hypervisor"),
            proc_readable: true,
            ..EnvSignals::default()
        };
        assert_eq!(
            detect_environment(&hypervisor),
            "Virtual Machine (Hypervisor)"
        );
    }

    #[test]
    fn test_parse_container_runtime_detects_docker_podman_lxc() {
        assert_eq!(parse_container_runtime("", "", true, false), Some("Docker"));
        assert_eq!(
            parse_container_runtime("4:cpu:/libpod-abc", "", false, false),
            Some("Podman")
        );
        assert_eq!(
            parse_container_runtime("", "/var/lib/lxc/demo cgroup cgroup2 rw", false, false),
            Some("LXC/LXD")
        );
        assert_eq!(
            parse_container_runtime("4:cpu:/user.slice", "/ ext4 rw", false, false),
            None
        );
    }

    #[test]
    fn test_parse_kubernetes_marker_uses_cgroup_and_env() {
        assert!(parse_kubernetes_marker(
            "0::/kubepods/burstable/pod1",
            "",
            false
        ));
        assert!(parse_kubernetes_marker("", "", true));
        assert!(!parse_kubernetes_marker("4:cpu:/docker/abc", "", false));
    }

    #[test]
    fn test_detect_environment_combines_runtime_and_orchestrator() {
        let signals = EnvSignals {
            runtime: Some("Docker"),
            kubernetes: true,
            proc_readable: true,
            ..EnvSignals::default()
        };
        assert_eq!(detect_environment(&signals), "Docker / Kubernetes");
    }

    #[test]
    fn test_detect_environment_reports_physical_without_markers() {
        let signals = EnvSignals {
            proc_readable: true,
            ..EnvSignals::default()
        };
        assert_eq!(detect_environment(&signals), "Physical");

        let unreadable = EnvSignals::default();
        assert_eq!(detect_environment(&unreadable), "N/A");
    }

    #[test]
    fn test_detect_environment_prefers_wsl() {
        let wsl_only = EnvSignals {
            wsl: Some("WSL2"),
            virt: Some("KVM"),
            proc_readable: true,
            ..EnvSignals::default()
        };
        assert_eq!(detect_environment(&wsl_only), "WSL2");

        let wsl_container = EnvSignals {
            wsl: Some("WSL2"),
            runtime: Some("Docker"),
            proc_readable: true,
            ..EnvSignals::default()
        };
        assert_eq!(detect_environment(&wsl_container), "WSL2 / Docker");
    }

    #[test]
    fn test_detect_environment_appends_jupyter() {
        let signals = EnvSignals {
            runtime: Some("Docker"),
            jupyter: true,
            proc_readable: true,
            ..EnvSignals::default()
        };
        assert_eq!(detect_environment(&signals), "Docker / Jupyter");

        let kubernetes = EnvSignals {
            kubernetes: true,
            jupyter: true,
            proc_readable: true,
            ..EnvSignals::default()
        };
        assert_eq!(detect_environment(&kubernetes), "Kubernetes / Jupyter");
    }

    /// The managed Jupyter pod only sets `JUPYTER_SERVER_URL` / `_ROOT` / `JUPYTER_PORT`, so a
    /// two-marker check reported it as plain `Kubernetes`.
    #[test]
    fn test_jupyter_marker_accepts_any_known_marker() {
        for marker in [
            "JUPYTER_RUNTIME_DIR",
            "JPY_PARENT_PID",
            "JUPYTER_SERVER_URL",
            "JUPYTER_SERVER_ROOT",
            "JUPYTER_PORT",
        ] {
            assert!(
                jupyter_marker_present(|name| name == marker),
                "{marker} should count as a Jupyter marker"
            );
        }
    }

    #[test]
    fn test_jupyter_marker_rejects_empty_environment() {
        assert!(!jupyter_marker_present(|_| false));
        assert!(!jupyter_marker_present(|name| name == "JUPYTER_TOKEN"));
    }

    #[test]
    fn test_parse_kubernetes_marker_is_case_insensitive() {
        assert!(parse_kubernetes_marker("0::/KUBEPODS/x", "", false));
        assert!(parse_container_runtime("4:cpu:/Docker/abc", "", false, false).is_some());
    }

    // ── Container row formatting ──

    #[test]
    fn test_fmt_bytes_short_uses_binary_units() {
        assert_eq!(fmt_bytes_short(536_870_912), "512 MiB");
        assert_eq!(fmt_bytes_short(185_069_568), "176.5 MiB");
        assert_eq!(fmt_bytes_short(0), "0 B");
        assert_eq!(fmt_bytes_short(1023), "1023 B");
        assert_eq!(fmt_bytes_short(1_073_741_824), "1 GiB");
    }

    #[test]
    fn test_fmt_mem_usage_matches_container_fixture() {
        assert_eq!(
            fmt_mem_usage(185_069_568, 536_870_912),
            "176.5 MiB / 512 MiB (34.5%)"
        );
    }

    #[test]
    fn test_fmt_mem_usage_handles_zero_limit() {
        assert_eq!(fmt_mem_usage(185_069_568, 0), "176.5 MiB / 0 B");
        assert_eq!(fmt_mem_usage(0, 0), "0 B / 0 B");
    }

    #[test]
    fn test_fmt_cpu_limit_matches_container_fixture() {
        assert_eq!(
            fmt_cpu_limit(Some((15_000, 100_000)), None).as_deref(),
            Some("0.15 vCPU")
        );
    }

    #[test]
    fn test_fmt_cpu_limit_handles_whole_and_half_cores() {
        assert_eq!(
            fmt_cpu_limit(Some((200_000, 100_000)), None).as_deref(),
            Some("2 vCPU")
        );
        assert_eq!(
            fmt_cpu_limit(Some((150_000, 100_000)), None).as_deref(),
            Some("1.5 vCPU")
        );
        assert_eq!(
            fmt_cpu_limit(None, Some(2)).as_deref(),
            Some("2 cores (cpuset)")
        );
        assert_eq!(
            fmt_cpu_limit(Some((800_000, 100_000)), Some(2)).as_deref(),
            Some("2 vCPU (2 cores)")
        );
        assert_eq!(fmt_cpu_limit(None, None), None);
    }

    #[test]
    fn test_fmt_container_cpu_usage_reports_share_of_quota() {
        // 15 ms of CPU over 200 ms = 0.075 cores, half of a 0.15 vCPU quota.
        assert_eq!(
            fmt_container_cpu_usage(15_000, 200_000, Some((15_000, 100_000))).as_deref(),
            Some("50.0% of 0.15 vCPU")
        );
    }

    #[test]
    fn test_fmt_container_cpu_usage_falls_back_to_one_core() {
        assert_eq!(
            fmt_container_cpu_usage(15_000, 200_000, None).as_deref(),
            Some("7.5% of a core")
        );
    }

    #[test]
    fn test_fmt_container_cpu_usage_rejects_zero_elapsed() {
        assert_eq!(fmt_container_cpu_usage(15_000, 0, None), None);
        assert_eq!(
            fmt_container_cpu_usage(15_000, 0, Some((15_000, 100_000))),
            None
        );
    }

    fn host_view() -> HostView<'static> {
        HostView {
            cpu: "Example CPU (8 cores) @ 3.00 GHz",
            cpu_model: "Example CPU",
            cpu_usage: "12.5%",
            gpu: "Example GPU",
            gpu_usage: "N/A",
            ram: "8.0 GiB / 32.0 GiB (25%)",
            disk: "100.0 GiB / 500.0 GiB (20%)",
            cores: 8,
            total_mem: 34_359_738_368,
            avail_cores: None,
        }
    }

    fn labels(rows: &[(&'static str, String)]) -> Vec<&'static str> {
        rows.iter().map(|(label, _)| *label).collect()
    }

    fn value(rows: &[(&'static str, String)], name: &str) -> Option<String> {
        rows.iter()
            .find(|(label, _)| *label == name)
            .map(|(_, value)| value.clone())
    }

    #[test]
    fn test_cpu_limits_are_overflow_safe() {
        // `period == u64::MAX` used to overflow `cores * period` in a debug
        // build. It must plan a finite limit instead of panicking.
        let limits = ResourceLimits {
            cpu: Some((1, u64::MAX)),
            ..ResourceLimits::default()
        };
        let rows = resource_rows(&host_view(), &limits);
        assert_eq!(value(&rows, "Host CPU").as_deref(), Some("8 vCPU"));
        assert_eq!(value(&rows, "CPU Limit").as_deref(), Some("0 vCPU"));

        // A huge quota against a 1 us period must not panic either.
        assert!(fmt_cpu_limit(Some((u64::MAX, 1)), None).is_some());
        assert!(fmt_cpu_limit(Some((u64::MAX, u64::MAX)), None).is_some());
    }

    #[test]
    fn test_resource_rows_keep_default_output_when_unlimited() {
        let rows = resource_rows(&host_view(), &ResourceLimits::default());
        assert_eq!(
            labels(&rows),
            vec!["CPU", "CPU Usage", "GPU", "GPU Usage", "Memory", "Disk"]
        );
    }

    #[test]
    fn test_resource_rows_report_container_limits() {
        let limits = ResourceLimits {
            container: true,
            cpu: Some((15_000, 100_000)),
            cpu_usage: Some("50.0% of 0.15 vCPU".to_string()),
            mem_limit: Some(536_870_912),
            mem_used: Some(185_069_568),
            uid: Some((1000, 1000)),
            user: Some("jovyan".to_string()),
            no_new_privs: Some(true),
            gpu_accessible: Some(false),
            ..ResourceLimits::default()
        };
        let rows = resource_rows(&host_view(), &limits);

        assert_eq!(
            labels(&rows),
            vec![
                "CPU",
                "Host CPU",
                "CPU Limit",
                "CPU Usage",
                "GPU",
                "GPU Usage",
                "Host RAM",
                "RAM Limit",
                "RAM Usage",
                "Disk",
                "User",
                "Privileges",
            ]
        );
        assert_eq!(value(&rows, "CPU").as_deref(), Some("Example CPU"));
        assert_eq!(value(&rows, "Host CPU").as_deref(), Some("8 vCPU"));
        assert_eq!(value(&rows, "CPU Limit").as_deref(), Some("0.15 vCPU"));
        assert_eq!(
            value(&rows, "CPU Usage").as_deref(),
            Some("50.0% of 0.15 vCPU")
        );
        assert_eq!(value(&rows, "Host RAM").as_deref(), Some("32 GiB"));
        assert_eq!(
            value(&rows, "RAM Limit").as_deref(),
            Some("512 MiB (335.5 MiB free)")
        );
        assert_eq!(
            value(&rows, "RAM Usage").as_deref(),
            Some("176.5 MiB / 512 MiB (34.5%)")
        );
        assert_eq!(
            value(&rows, "GPU").as_deref(),
            Some("Example GPU (no device access)")
        );
        assert_eq!(
            value(&rows, "Privileges").as_deref(),
            Some("Restricted (NoNewPrivs)")
        );
        assert_eq!(value(&rows, "User").as_deref(), Some("jovyan (UID 1000)"));
        assert!(value(&rows, "Environment").is_none());
        assert!(value(&rows, "Memory").is_none());
    }

    #[test]
    fn test_resource_rows_show_disk_quota_only_when_known() {
        let limits = ResourceLimits {
            disk_quota: Some("10 GiB".to_string()),
            ..ResourceLimits::default()
        };
        let rows = resource_rows(&host_view(), &limits);
        assert_eq!(value(&rows, "Disk Quota").as_deref(), Some("10 GiB"));
    }

    #[test]
    fn test_parse_pci_gpu_class_accepts_display_classes() {
        assert_eq!(parse_pci_gpu_class("0x030000"), Some(true));
        assert_eq!(parse_pci_gpu_class("0x030200"), Some(true));
        assert_eq!(parse_pci_gpu_class("0x038000"), Some(true));
        assert_eq!(parse_pci_gpu_class("0x020000"), Some(false));
        assert_eq!(parse_pci_gpu_class(""), None);
        assert_eq!(parse_pci_gpu_class("0xzz0000"), None);
        assert_eq!(parse_pci_gpu_class("0x+20000"), None);
        assert_eq!(parse_pci_gpu_class("0x03"), None);
    }

    #[test]
    fn test_pci_gpu_scan_reports_unavailable_for_invalid_directory() {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert_eq!(scan_pci_gpu(&manifest), "N/A");
    }

    #[test]
    fn test_pci_gpu_scan_distinguishes_no_adapter_from_invalid_class() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pci");
        assert_eq!(scan_pci_gpu(&fixtures.join("no-adapter")), "None");
        assert_eq!(scan_pci_gpu(&fixtures.join("invalid-class")), "N/A");
    }

    #[test]
    fn test_parse_lspci_gpu_matches_class_and_rejects_placeholders() {
        let ethernet = "3d:00.0 Ethernet controller: Intel Corporation Ethernet Controller";
        let placeholder = "00:01.0 VGA compatible controller: Unknown";
        let gpu = "00:02.0 3D controller: NVIDIA Corporation Device";
        assert_eq!(parse_lspci_gpu(ethernet), None);
        assert_eq!(parse_lspci_gpu(placeholder), None);
        assert_eq!(
            parse_lspci_gpu(&format!("{ethernet}\n{placeholder}\n{gpu}")),
            Some("NVIDIA Corporation Device")
        );
    }

    #[test]
    fn test_resource_rows_do_not_annotate_missing_gpu() {
        let limits = ResourceLimits {
            container: true,
            gpu_accessible: Some(false),
            ..ResourceLimits::default()
        };
        for (gpu, expected) in [("Unknown", "N/A"), ("N/A", "N/A"), ("None", "None")] {
            let host = HostView { gpu, ..host_view() };
            let rows = resource_rows(&host, &limits);
            assert_eq!(value(&rows, "GPU").as_deref(), Some(expected));
        }
    }

    #[test]
    fn test_pci_gpu_vendor_name_maps_known_vendors() {
        assert_eq!(pci_gpu_vendor_name("0x10de"), "NVIDIA");
        assert_eq!(pci_gpu_vendor_name("0x1002"), "AMD");
        assert_eq!(pci_gpu_vendor_name("0x8086"), "Intel");
        assert_eq!(pci_gpu_vendor_name("0x1234"), "QEMU");
        assert_eq!(pci_gpu_vendor_name("0xffff"), "PCI GPU");
    }

    #[test]
    fn test_resource_rows_omit_duplicate_limit_when_equal_to_host() {
        let limits = ResourceLimits {
            cpu: Some((800_000, 100_000)),
            cpuset: Some(8),
            mem_limit: Some(34_359_738_368),
            mem_used: Some(1_073_741_824),
            uid: Some((1000, 1000)),
            ..ResourceLimits::default()
        };
        let rows = resource_rows(&host_view(), &limits);
        assert_eq!(
            labels(&rows),
            vec!["CPU", "CPU Usage", "GPU", "GPU Usage", "Memory", "Disk"]
        );
        assert!(value(&rows, "Host CPU").is_none());
        assert!(value(&rows, "Host RAM").is_none());
    }

    #[test]
    fn test_resource_rows_render_bounded_swap() {
        let limits = ResourceLimits {
            swap_limit: Some(1_073_741_824),
            swap_used: Some(268_435_456),
            ..ResourceLimits::default()
        };
        let rows = resource_rows(&host_view(), &limits);
        assert_eq!(
            value(&rows, "Swap").as_deref(),
            Some("256 MiB / 1 GiB (25.0%)")
        );
        assert_eq!(
            labels(&rows),
            vec![
                "CPU",
                "CPU Usage",
                "GPU",
                "GPU Usage",
                "Memory",
                "Swap",
                "Disk"
            ]
        );
    }

    #[test]
    fn test_resource_rows_omit_zero_swap_limit() {
        for used in [Some(0), Some(1_048_576)] {
            let limits = ResourceLimits {
                swap_limit: Some(0),
                swap_used: used,
                ..ResourceLimits::default()
            };
            let rows = resource_rows(&host_view(), &limits);
            assert!(
                value(&rows, "Swap").is_none(),
                "swap_used={used:?} must not print a row"
            );
        }
    }

    #[test]
    fn test_user_row_reports_effective_uid() {
        let limits = ResourceLimits {
            uid: Some((1000, 0)),
            user: Some("jovyan".to_string()),
            ..ResourceLimits::default()
        };
        assert_eq!(
            user_row(&limits).as_deref(),
            Some("jovyan (UID 1000), EUID 0")
        );
    }

    #[test]
    fn test_resource_rows_add_privileges_only_when_meaningful() {
        let limited = ResourceLimits {
            cpu: Some((15_000, 100_000)),
            cpuset: Some(2),
            uid: Some((1000, 1000)),
            ..ResourceLimits::default()
        };
        let rows = resource_rows(&host_view(), &limited);
        assert!(value(&rows, "User").is_none());
        assert!(value(&rows, "Privileges").is_none());

        let root = ResourceLimits {
            uid: Some((0, 0)),
            ..ResourceLimits::default()
        };
        let rows = resource_rows(&host_view(), &root);
        assert_eq!(value(&rows, "Privileges").as_deref(), Some("root"));
    }

    #[test]
    fn test_resource_rows_note_cpu_availability_on_host_row() {
        let limits = ResourceLimits {
            cpu: Some((15_000, 100_000)),
            ..ResourceLimits::default()
        };
        let mut host = host_view();
        host.avail_cores = Some(2);
        let rows = resource_rows(&host, &limits);
        assert_eq!(
            value(&rows, "Host CPU").as_deref(),
            Some("8 vCPU [2 of 8 CPUs available]")
        );
        assert_eq!(value(&rows, "CPU").as_deref(), Some("Example CPU"));

        // `available_parallelism` cannot exceed the host count, but a bogus
        // number must never print `[16 of 8 CPUs available]`.
        host.avail_cores = Some(16);
        let rows = resource_rows(&host, &limits);
        assert_eq!(value(&rows, "Host CPU").as_deref(), Some("8 vCPU"));
    }
}
