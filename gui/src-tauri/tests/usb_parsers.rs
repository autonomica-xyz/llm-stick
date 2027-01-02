use llm_stick_gui_lib::{
    parse_diskutil_info_plist, parse_lsblk_json, parse_windows_disks_json,
};
use std::collections::HashSet;

#[test]
fn linux_parser_lists_usb_and_hides_system_disks() {
    let json = include_str!("fixtures/lsblk-linux.json");
    let mut system = HashSet::new();
    system.insert("nvme0n1".into());
    system.insert("vda".into());
    let drives = parse_lsblk_json(json, &system, 32_000_000_000).unwrap();
    let ids: Vec<_> = drives.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, vec!["sdb", "sdc"]);
    let kingston = &drives[0];
    assert_eq!(kingston.vendor, "Kingston");
    assert!(kingston.mountpoints.contains(&"/media/usb".into()));
    assert!(!kingston.too_small);
    assert!(drives[1].too_small);
    assert!(!ids.contains(&"nvme0n1"));
    assert!(!ids.contains(&"sda"));
    assert!(!ids.contains(&"vda"));
}

#[test]
fn macos_parser_accepts_usb_and_rejects_internal() {
    let usb = include_str!("fixtures/diskutil-usb.plist");
    let internal = include_str!("fixtures/diskutil-internal.plist");
    let drive = parse_diskutil_info_plist(usb, 32_000_000_000)
        .unwrap()
        .expect("usb disk");
    assert_eq!(drive.id, "disk4");
    assert_eq!(drive.vendor, "Kingston");
    assert_eq!(drive.size_bytes, 64_023_257_088);
    assert!(parse_diskutil_info_plist(internal, 32_000_000_000)
        .unwrap()
        .is_none());
}

#[test]
fn windows_parser_keeps_usb_and_drops_boot_disk() {
    let json = include_str!("fixtures/windows-disks.json");
    let drives = parse_windows_disks_json(json, 32_000_000_000).unwrap();
    let ids: Vec<_> = drives.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, vec!["PhysicalDrive2", "PhysicalDrive3"]);
    assert_eq!(drives[0].path, r"\\.\PhysicalDrive2");
    assert!(drives[1].too_small);
}
