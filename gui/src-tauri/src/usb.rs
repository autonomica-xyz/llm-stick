use crate::error::{AppError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UsbDrive {
    pub id: String,
    pub path: String,
    pub vendor: String,
    pub model: String,
    pub size_bytes: u64,
    pub size_label: String,
    pub removable: bool,
    pub transport: String,
    pub mountpoints: Vec<String>,
    pub system: bool,
    pub too_small: bool,
}

pub fn format_size(bytes: u64) -> String {
    const GB: f64 = 1_000_000_000.0;
    const MB: f64 = 1_000_000.0;
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / GB)
    } else {
        format!("{:.0} MB", bytes as f64 / MB)
    }
}

pub fn list_usb_drives(min_bytes: u64, dry_run: bool) -> Result<Vec<UsbDrive>> {
    if dry_run {
        return Ok(simulate_drives(min_bytes));
    }
    #[cfg(target_os = "linux")]
    {
        linux_list(min_bytes)
    }
    #[cfg(target_os = "macos")]
    {
        macos_list(min_bytes)
    }
    #[cfg(target_os = "windows")]
    {
        windows_list(min_bytes)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = min_bytes;
        Err(AppError::msg("USB enumeration is not supported on this OS"))
    }
}

pub fn simulate_drives(min_bytes: u64) -> Vec<UsbDrive> {
    let mut drives = vec![
        drive(
            "sim-kingston",
            "/dev/sim-kingston",
            "Kingston",
            "DataTraveler 70",
            64_000_000_000,
            true,
            "usb",
            vec![],
            false,
        ),
        drive(
            "sim-sandisk",
            "/dev/sim-sandisk",
            "SanDisk",
            "Ultra USB 3.0",
            32_000_000_000,
            true,
            "usb",
            vec!["/media/sandisk".into()],
            false,
        ),
        drive(
            "sim-small",
            "/dev/sim-small",
            "Generic",
            "8GB Flash",
            8_000_000_000,
            true,
            "usb",
            vec![],
            false,
        ),
    ];
    for d in &mut drives {
        d.too_small = d.size_bytes < min_bytes;
    }
    drives
}

#[allow(clippy::too_many_arguments)]
fn drive(
    id: &str,
    path: &str,
    vendor: &str,
    model: &str,
    size: u64,
    removable: bool,
    transport: &str,
    mounts: Vec<String>,
    system: bool,
) -> UsbDrive {
    UsbDrive {
        id: id.into(),
        path: path.into(),
        vendor: vendor.into(),
        model: model.into(),
        size_bytes: size,
        size_label: format_size(size),
        removable,
        transport: transport.into(),
        mountpoints: mounts,
        system,
        too_small: false,
    }
}

pub fn parse_lsblk_json(json: &str, system_disks: &HashSet<String>, min_bytes: u64) -> Result<Vec<UsbDrive>> {
    let value: Value = serde_json::from_str(json)?;
    let devices = value
        .get("blockdevices")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::msg("lsblk JSON missing blockdevices"))?;
    let mut out = Vec::new();
    for dev in devices {
        if let Some(drive) = linux_drive_from_value(dev, system_disks, min_bytes) {
            out.push(drive);
        }
    }
    Ok(out)
}

fn linux_drive_from_value(dev: &Value, system_disks: &HashSet<String>, min_bytes: u64) -> Option<UsbDrive> {
    let dtype = json_str(dev, "type")?;
    if dtype != "disk" {
        return None;
    }
    let name = json_str(dev, "name")?;
    let tran = json_str(dev, "tran").unwrap_or_default();
    let rm = json_bool(dev, "rm") || json_num(dev, "rm") == Some(1);
    let hotplug = json_bool(dev, "hotplug") || json_num(dev, "hotplug") == Some(1);
    let usb = tran.eq_ignore_ascii_case("usb") || (rm && hotplug && tran.is_empty());
    if !usb {
        return None;
    }
    let size = json_u64(dev, "size").unwrap_or(0);
    let mounts = collect_mounts(dev);
    let system = system_disks.contains(&name)
        || mounts.iter().any(|m| is_system_mount(m))
        || name.starts_with("nvme")
        || name.starts_with("vd")
        || name.starts_with("mmcblk") && !usb;
    if system {
        return None;
    }
    let vendor = json_str(dev, "vendor").unwrap_or_default().trim().to_string();
    let model = json_str(dev, "model").unwrap_or_default().trim().to_string();
    Some(UsbDrive {
        id: name.clone(),
        path: format!("/dev/{name}"),
        vendor,
        model,
        size_bytes: size,
        size_label: format_size(size),
        removable: true,
        transport: if tran.is_empty() { "usb".into() } else { tran },
        mountpoints: mounts,
        system: false,
        too_small: size < min_bytes,
    })
}

fn collect_mounts(dev: &Value) -> Vec<String> {
    let mut mounts = Vec::new();
    push_mounts(dev, &mut mounts);
    if let Some(children) = dev.get("children").and_then(|v| v.as_array()) {
        for child in children {
            push_mounts(child, &mut mounts);
            if let Some(grand) = child.get("children").and_then(|v| v.as_array()) {
                for g in grand {
                    push_mounts(g, &mut mounts);
                }
            }
        }
    }
    mounts
}

fn push_mounts(dev: &Value, mounts: &mut Vec<String>) {
    match dev.get("mountpoints") {
        Some(Value::Array(arr)) => {
            for m in arr {
                if let Some(s) = m.as_str() {
                    if !s.is_empty() {
                        mounts.push(s.to_string());
                    }
                }
            }
        }
        Some(Value::String(s)) if !s.is_empty() => mounts.push(s.clone()),
        _ => {
            if let Some(s) = json_str(dev, "mountpoint") {
                if !s.is_empty() {
                    mounts.push(s);
                }
            }
        }
    }
}

fn is_system_mount(mp: &str) -> bool {
    matches!(mp, "/" | "/boot" | "/boot/efi" | "/home" | "/usr" | "/var")
}

pub fn linux_system_disks_from_lsblk(json: &str, root_source: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    if let Ok(value) = serde_json::from_str::<Value>(json) {
        if let Some(devices) = value.get("blockdevices").and_then(|v| v.as_array()) {
            walk_system(devices, root_source, &mut set, None);
        }
    }
    set
}

fn walk_system(devices: &[Value], root_source: &str, set: &mut HashSet<String>, parent: Option<&str>) {
    for dev in devices {
        let name = json_str(dev, "name").unwrap_or_default();
        let path = format!("/dev/{name}");
        let mounts = collect_mounts(dev);
        let is_root = path == root_source
            || root_source.starts_with(&path)
            || mounts.iter().any(|m| is_system_mount(m));
        if is_root {
            if json_str(dev, "type").as_deref() == Some("disk") {
                set.insert(name.clone());
            } else if let Some(p) = parent {
                set.insert(p.to_string());
            }
        }
        if let Some(children) = dev.get("children").and_then(|v| v.as_array()) {
            let disk_name = if json_str(dev, "type").as_deref() == Some("disk") {
                Some(name.as_str())
            } else {
                parent
            };
            walk_system(children, root_source, set, disk_name);
        }
    }
}

pub fn parse_diskutil_info_plist(plist_xml: &str, min_bytes: u64) -> Result<Option<UsbDrive>> {
    let value: plist::Value = plist::from_bytes(plist_xml.as_bytes())
        .or_else(|_| plist::Value::from_reader_xml(plist_xml.as_bytes()))
        .map_err(|e| AppError::msg(format!("diskutil plist: {e}")))?;
    let dict = value
        .as_dictionary()
        .ok_or_else(|| AppError::msg("diskutil plist is not a dictionary"))?;
    let whole = dict
        .get("WholeDisk")
        .and_then(|v| v.as_boolean())
        .unwrap_or(false);
    if !whole {
        return Ok(None);
    }
    let internal = dict
        .get("Internal")
        .and_then(|v| v.as_boolean())
        .unwrap_or(true);
    let bus = dict
        .get("BusProtocol")
        .and_then(|v| v.as_string())
        .unwrap_or("")
        .to_string();
    let removable = dict
        .get("Removable")
        .or_else(|| dict.get("RemovableMedia"))
        .and_then(|v| v.as_boolean())
        .unwrap_or(false);
    let ejectable = dict
        .get("Ejectable")
        .and_then(|v| v.as_boolean())
        .unwrap_or(false);
    let usb = bus.eq_ignore_ascii_case("USB") || ((removable || ejectable) && !internal);
    if internal || !usb {
        return Ok(None);
    }
    let id = dict
        .get("DeviceIdentifier")
        .and_then(|v| v.as_string())
        .unwrap_or("")
        .to_string();
    if id.is_empty() {
        return Ok(None);
    }
    let size = dict
        .get("TotalSize")
        .and_then(|v| v.as_unsigned_integer())
        .or_else(|| dict.get("Size").and_then(|v| v.as_unsigned_integer()))
        .unwrap_or(0);
    let model = dict
        .get("MediaName")
        .or_else(|| dict.get("IORegistryEntryName"))
        .and_then(|v| v.as_string())
        .unwrap_or("USB drive")
        .to_string();
    let vendor = dict
        .get("DeviceVendor")
        .and_then(|v| v.as_string())
        .unwrap_or("")
        .to_string();
    let mount = dict
        .get("MountPoint")
        .and_then(|v| v.as_string())
        .unwrap_or("")
        .to_string();
    let mut mounts = Vec::new();
    if !mount.is_empty() {
        mounts.push(mount);
    }
    Ok(Some(UsbDrive {
        id: id.clone(),
        path: format!("/dev/{id}"),
        vendor,
        model,
        size_bytes: size,
        size_label: format_size(size),
        removable: true,
        transport: if bus.is_empty() { "usb".into() } else { bus.to_ascii_lowercase() },
        mountpoints: mounts,
        system: false,
        too_small: size < min_bytes,
    }))
}

pub fn parse_windows_disks_json(json: &str, min_bytes: u64) -> Result<Vec<UsbDrive>> {
    let value: Value = serde_json::from_str(json)?;
    let items: Vec<Value> = match value {
        Value::Array(a) => a,
        other => vec![other],
    };
    let mut out = Vec::new();
    for item in items {
        let bus = json_str(&item, "BusType").unwrap_or_default();
        if !bus.eq_ignore_ascii_case("USB") {
            continue;
        }
        let is_boot = json_bool(&item, "IsBoot") || json_bool(&item, "IsSystem");
        if is_boot {
            continue;
        }
        let number = json_u64(&item, "Number").or_else(|| json_u64(&item, "DeviceId")).unwrap_or(0);
        let size = json_u64(&item, "Size").unwrap_or(0);
        let name = json_str(&item, "FriendlyName")
            .or_else(|| json_str(&item, "Model"))
            .unwrap_or_else(|| "USB drive".into());
        let vendor = json_str(&item, "Vendor").unwrap_or_default();
        let id = format!("PhysicalDrive{number}");
        out.push(UsbDrive {
            id: id.clone(),
            path: format!(r"\\.\{id}"),
            vendor,
            model: name.trim().to_string(),
            size_bytes: size,
            size_label: format_size(size),
            removable: true,
            transport: "usb".into(),
            mountpoints: json_str(&item, "Mount")
                .filter(|s| !s.is_empty())
                .into_iter()
                .collect(),
            system: false,
            too_small: size < min_bytes,
        });
    }
    Ok(out)
}

fn json_str(v: &Value, key: &str) -> Option<String> {
    match v.get(key) {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn json_bool(v: &Value, key: &str) -> bool {
    matches!(v.get(key), Some(Value::Bool(true)))
}

fn json_u64(v: &Value, key: &str) -> Option<u64> {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_f64().map(|f| f as u64)),
        Some(Value::String(s)) => s.parse().ok(),
        _ => None,
    }
}

fn json_num(v: &Value, key: &str) -> Option<u64> {
    json_u64(v, key)
}

#[cfg(target_os = "linux")]
fn linux_list(min_bytes: u64) -> Result<Vec<UsbDrive>> {
    let output = Command::new("lsblk")
        .args([
            "-J",
            "-b",
            "-o",
            "NAME,TYPE,TRAN,SIZE,VENDOR,MODEL,MOUNTPOINTS,RM,HOTPLUG,FSTYPE,LABEL",
        ])
        .output()?;
    if !output.status.success() {
        return Err(AppError::msg(format!(
            "lsblk failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    let json = String::from_utf8_lossy(&output.stdout).to_string();
    let root = Command::new("findmnt")
        .args(["-no", "SOURCE", "/"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let system = linux_system_disks_from_lsblk(&json, &root);
    parse_lsblk_json(&json, &system, min_bytes)
}

#[cfg(target_os = "macos")]
fn macos_list(min_bytes: u64) -> Result<Vec<UsbDrive>> {
    let list = Command::new("diskutil")
        .args(["list", "-plist", "physical"])
        .output()?;
    if !list.status.success() {
        return Err(AppError::msg("diskutil list failed"));
    }
    let value: plist::Value = plist::from_reader_xml(list.stdout.as_slice())
        .map_err(|e| AppError::msg(format!("diskutil list plist: {e}")))?;
    let disks = value
        .as_dictionary()
        .and_then(|d| d.get("WholeDisks"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for disk in disks {
        let Some(id) = disk.as_string() else { continue };
        let info = Command::new("diskutil")
            .args(["info", "-plist", id])
            .output()?;
        if !info.status.success() {
            continue;
        }
        let xml = String::from_utf8_lossy(&info.stdout);
        if let Some(drive) = parse_diskutil_info_plist(&xml, min_bytes)? {
            out.push(drive);
        }
    }
    Ok(out)
}

#[cfg(target_os = "windows")]
fn windows_list(min_bytes: u64) -> Result<Vec<UsbDrive>> {
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-Disk | Select-Object Number,FriendlyName,SerialNumber,Size,BusType,IsBoot,IsSystem | ConvertTo-Json -Compress",
        ])
        .output()?;
    if !output.status.success() {
        return Err(AppError::msg(format!(
            "Get-Disk failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    parse_windows_disks_json(&String::from_utf8_lossy(&output.stdout), min_bytes)
}

pub fn find_drive<'a>(drives: &'a [UsbDrive], id: &str) -> Result<&'a UsbDrive> {
    drives
        .iter()
        .find(|d| d.id == id || d.path == id)
        .ok_or_else(|| AppError::msg(format!("USB drive {id} is no longer available")))
}

pub fn assert_safe_target(drive: &UsbDrive, min_bytes: u64, confirm: &str) -> Result<()> {
    if drive.system {
        return Err(AppError::msg("Refusing to write the system disk."));
    }
    if !drive.removable && !drive.transport.eq_ignore_ascii_case("usb") {
        return Err(AppError::msg("Target is not a removable USB drive."));
    }
    if drive.size_bytes < min_bytes {
        return Err(AppError::msg(format!(
            "{} holds {}, which is smaller than the {} needed.",
            drive.id,
            drive.size_label,
            format_size(min_bytes)
        )));
    }
    if confirm.trim() != drive.id {
        return Err(AppError::msg(format!(
            "Type {} to confirm erasing that drive.",
            drive.id
        )));
    }
    Ok(())
}
