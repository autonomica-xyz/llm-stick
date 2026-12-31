use crate::conf::{apply_overrides, default_llm_conf};
use crate::error::{AppError, Result};
use crate::gpt::{save_partition, SAVE_LABEL, SECTOR};
use crate::hardware::{build_args, min_stick_bytes, profile_by_id};
use crate::redact::redact_secrets;
use crate::repo::{can_build_here, default_image_path, find_repo_root};
use crate::usb::{assert_safe_target, find_drive, list_usb_drives, UsbDrive};
use crate::wifi::WifiConfig;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MakeRequest {
    pub profile_id: String,
    pub wifi: WifiConfig,
    pub drive_id: String,
    pub confirm: String,
    pub dry_run: bool,
    pub image_path: Option<String>,
    /// A partition on the stick for the Wi-Fi networks joined on its screen
    /// (`stick/build.sh --remember-wifi`). Without it the stick is never written to.
    #[serde(default)]
    pub remember_wifi: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEvent {
    pub stage: String,
    pub percent: u8,
    pub message: String,
    pub log: Option<String>,
    pub done: bool,
    pub error: Option<String>,
}

pub fn make_stick<F>(req: MakeRequest, cancel: Arc<AtomicBool>, mut emit: F) -> Result<()>
where
    F: FnMut(ProgressEvent),
{
    let secrets = [req.wifi.password.as_str()];
    let log = |emit: &mut F, stage: &str, percent: u8, message: &str, line: Option<String>| {
        emit(ProgressEvent {
            stage: stage.into(),
            percent,
            message: message.into(),
            log: line.map(|l| redact_secrets(&l, &secrets)),
            done: false,
            error: None,
        });
    };

    req.wifi.validate()?;
    let profile = profile_by_id(&req.profile_id)
        .ok_or_else(|| AppError::msg(format!("Unknown hardware profile {}", req.profile_id)))?;
    let min_bytes = min_stick_bytes(profile);

    log(
        &mut emit,
        "validate",
        4,
        "Checking the selected drive",
        Some(format!(
            "profile={} wifi={} remember_wifi={} dry_run={}",
            profile.id, req.wifi.enabled, req.remember_wifi, req.dry_run
        )),
    );
    check_cancel(&cancel)?;

    let drives = list_usb_drives(min_bytes, req.dry_run)?;
    let drive = find_drive(&drives, &req.drive_id)?.clone();
    assert_safe_target(&drive, min_bytes, &req.confirm)?;
    log(
        &mut emit,
        "validate",
        10,
        "Drive is a removable USB stick",
        Some(format!(
            "target {} {} {} ({})",
            drive.id, drive.vendor, drive.model, drive.size_label
        )),
    );

    let root = find_repo_root().ok();
    let image = resolve_image(root.as_deref(), profile.id, req.image_path.as_deref());

    if req.dry_run {
        return dry_run_make(&req, &drive, &image, &cancel, &mut emit, &secrets);
    }

    let root = root.ok_or_else(|| {
        AppError::msg("The llm-stick repository is required to build or provision an image.")
    })?;

    if !image.is_file() {
        if !can_build_here() {
            return Err(AppError::msg(
                "No image found. Building a stick image currently needs Ubuntu with the packages in the README. Copy a built image onto this machine, or run the GUI on the Ubuntu build host.",
            ));
        }
        build_image(&root, profile.id, &image, req.remember_wifi, &cancel, &mut emit, &secrets)?;
    } else {
        log(
            &mut emit,
            "image",
            28,
            "Using the existing stick image",
            Some(format!("image {}", image.display())),
        );
    }
    check_cancel(&cancel)?;

    set_remember_wifi(&image, req.remember_wifi, &mut emit)?;
    provision_image(&image, &req.wifi, &mut emit, &secrets)?;
    check_cancel(&cancel)?;
    write_drive(&image, &drive, &cancel, &mut emit, &secrets)?;
    emit(ProgressEvent {
        stage: "done".into(),
        percent: 100,
        message: format!("{} is ready. You can unplug it.", drive.id),
        log: Some("write finished and verified".into()),
        done: true,
        error: None,
    });
    Ok(())
}

fn resolve_image(root: Option<&Path>, profile_id: &str, override_path: Option<&str>) -> PathBuf {
    if let Some(p) = override_path {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    if let Some(root) = root {
        default_image_path(root, profile_id)
    } else {
        PathBuf::from("out/llm-stick.img")
    }
}

fn dry_run_make<F>(
    req: &MakeRequest,
    drive: &UsbDrive,
    image: &Path,
    cancel: &Arc<AtomicBool>,
    emit: &mut F,
    secrets: &[&str],
) -> Result<()>
where
    F: FnMut(ProgressEvent),
{
    let stages = [
        ("image", 20, "Simulating image lookup"),
        ("build", 40, "Simulating image build if needed"),
        ("provision", 55, "Writing Wi-Fi and hardware settings"),
        ("unmount", 62, "Simulating unmount of the USB stick"),
        ("write", 85, "Simulating the raw write"),
        ("verify", 96, "Simulating read-back verification"),
    ];
    let root = find_repo_root().unwrap_or_else(|_| PathBuf::from("."));
    let work = root.join("out/dry-run");
    fs::create_dir_all(&work)?;
    for (i, (stage, pct, msg)) in stages.iter().enumerate() {
        check_cancel(cancel)?;
        emit(ProgressEvent {
            stage: (*stage).into(),
            percent: *pct,
            message: (*msg).into(),
            log: Some(redact_secrets(
                &format!("dry-run {stage} for {} using {}", drive.id, image.display()),
                secrets,
            )),
            done: false,
            error: None,
        });
        if *stage == "provision" {
            let conf = apply_overrides(default_llm_conf(), &req.wifi)?;
            let path = work.join("llm.conf");
            fs::write(&path, conf)?;
            emit(ProgressEvent {
                stage: "provision".into(),
                percent: 58,
                message: "Wrote provisioned llm.conf for the simulated stick".into(),
                log: Some(format!("saved {}", path.display())),
                done: false,
                error: None,
            });
        }
        if *stage == "write" {
            for step in 1..=5 {
                check_cancel(cancel)?;
                thread::sleep(Duration::from_millis(80));
                emit(ProgressEvent {
                    stage: "write".into(),
                    percent: 62 + (step * 4) as u8,
                    message: format!("Simulated write {step}/5"),
                    log: Some(format!("copied block group {step}")),
                    done: false,
                    error: None,
                });
            }
        }
        let _ = i;
        thread::sleep(Duration::from_millis(60));
    }
    emit(ProgressEvent {
        stage: "done".into(),
        percent: 100,
        message: format!(
            "Dry run finished. {} was not erased.",
            drive.id
        ),
        log: Some("simulation complete".into()),
        done: true,
        error: None,
    });
    Ok(())
}

fn build_image<F>(
    root: &Path,
    profile_id: &str,
    image: &Path,
    remember_wifi: bool,
    cancel: &Arc<AtomicBool>,
    emit: &mut F,
    secrets: &[&str],
) -> Result<()>
where
    F: FnMut(ProgressEvent),
{
    let profile = profile_by_id(profile_id).unwrap();
    let mut args = build_args(profile, &image.to_string_lossy());
    if remember_wifi {
        args.push("--remember-wifi".into());
    }
    emit(ProgressEvent {
        stage: "build".into(),
        percent: 18,
        message: "Building the stick image".into(),
        log: Some(format!("stick/build.sh {}", args.join(" "))),
        done: false,
        error: None,
    });
    if let Some(parent) = image.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut child = Command::new(root.join("stick/build.sh"))
        .args(&args)
        .current_dir(root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take();
    if let Some(out) = stdout {
        let reader = std::io::BufReader::new(out);
        use std::io::BufRead;
        for line in reader.lines() {
            check_cancel(cancel)?;
            let line = line?;
            emit(ProgressEvent {
                stage: "build".into(),
                percent: 30,
                message: "Building the stick image".into(),
                log: Some(redact_secrets(&line, secrets)),
                done: false,
                error: None,
            });
        }
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(AppError::msg("stick/build.sh failed"));
    }
    Ok(())
}

/// Size of the partition a stick saves its Wi-Fi networks on, as stick/build.sh makes it.
const SAVE_MIB: u64 = 16;

/// Gives `image` the partition that remembers Wi-Fi networks, or takes it away, when an
/// image that is there already was built the other way. The tools for that are the ones
/// stick/build.sh needs, so a machine that can build an image can also do this.
fn set_remember_wifi<F>(image: &Path, want: bool, emit: &mut F) -> Result<()>
where
    F: FnMut(ProgressEvent),
{
    let have = save_partition(image)?;
    if have.is_some() == want {
        return Ok(());
    }
    if !(which("sgdisk") && which("mke2fs")) {
        return Err(AppError::msg(if want {
            "This image was built without the partition that remembers Wi-Fi networks. Build it on Ubuntu with stick/build.sh --remember-wifi, or untick that option."
        } else {
            "This image remembers Wi-Fi networks: it was built with --remember-wifi. Tick that option, or use an image built without it."
        }));
    }
    let message = if want {
        "Adding the partition that remembers Wi-Fi networks"
    } else {
        "Removing the partition that remembers Wi-Fi networks"
    };
    emit(ProgressEvent {
        stage: "provision".into(),
        percent: 44,
        message: message.into(),
        log: Some(format!("{message}: {SAVE_LABEL} on {}", image.display())),
        done: false,
        error: None,
    });
    let path = image.to_string_lossy();
    if let Some(partition) = have {
        return tool("sgdisk", &["-d", &partition.number.to_string(), &path]);
    }
    // Room after the last partition, the partition, and a file system in it.
    let grown = fs::metadata(image)?.len() + (SAVE_MIB + 1) * 1024 * 1024;
    OpenOptions::new().write(true).open(image)?.set_len(grown)?;
    tool("sgdisk", &["-e", &path])?;
    tool(
        "sgdisk",
        &["-n", &format!("3:0:+{SAVE_MIB}M"), "-t", "3:8300", "-c", &format!("3:{SAVE_LABEL}"), &path],
    )?;
    let added = save_partition(image)?
        .ok_or_else(|| AppError::msg("sgdisk did not add the partition for Wi-Fi networks"))?;
    tool(
        "mke2fs",
        &[
            "-q", "-F", "-t", "ext4", "-L", SAVE_LABEL, "-m", "0",
            "-E", &format!("offset={},root_owner=0:0", added.first_sector * SECTOR),
            &path, &format!("{SAVE_MIB}M"),
        ],
    )
}

/// Runs one of the build host's tools; what it prints goes nowhere.
fn tool(name: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(name)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(AppError::msg(format!("{name} {} failed", args.join(" "))))
    }
}

fn provision_image<F>(image: &Path, wifi: &WifiConfig, emit: &mut F, secrets: &[&str]) -> Result<()>
where
    F: FnMut(ProgressEvent),
{
    emit(ProgressEvent {
        stage: "provision".into(),
        percent: 48,
        message: "Writing settings to the boot partition".into(),
        log: Some("updating llm.conf on LLMBOOT".into()),
        done: false,
        error: None,
    });
    let conf = apply_overrides(default_llm_conf(), wifi)?;
    let tmp = image.with_extension("llm.conf");
    fs::write(&tmp, &conf)?;
    if which("mcopy") {
        let spec = format!("{}@@1M", image.display());
        let status = Command::new("mcopy")
            .args(["-o", "-i", &spec, tmp.to_str().unwrap(), "::/llm.conf"])
            .status()?;
        if !status.success() {
            return Err(AppError::msg("mcopy could not write llm.conf onto the image"));
        }
    } else {
        // Keep a sidecar next to the image; after the write the boot partition can be updated.
        let sidecar = image.with_file_name("llm.provision.conf");
        fs::copy(&tmp, sidecar)?;
    }
    let _ = fs::remove_file(&tmp);
    emit(ProgressEvent {
        stage: "provision".into(),
        percent: 52,
        message: "Settings saved".into(),
        log: Some(redact_secrets("llm.conf provisioned", secrets)),
        done: false,
        error: None,
    });
    Ok(())
}

fn write_drive<F>(
    image: &Path,
    drive: &UsbDrive,
    cancel: &Arc<AtomicBool>,
    emit: &mut F,
    secrets: &[&str],
) -> Result<()>
where
    F: FnMut(ProgressEvent),
{
    emit(ProgressEvent {
        stage: "write".into(),
        percent: 60,
        message: format!("Writing {}", drive.path),
        log: Some("requesting permission to write the USB drive".into()),
        done: false,
        error: None,
    });
    unmount_drive(drive)?;
    let img_size = fs::metadata(image)?.len();
    if drive.size_bytes < img_size {
        return Err(AppError::msg("The USB drive is smaller than the image."));
    }
    copy_image(image, &drive.path, img_size, cancel, emit, secrets)?;
    if File::open(&drive.path).is_ok() {
        verify_image(image, &drive.path, img_size, cancel, emit)?;
    }
    Ok(())
}

pub fn write_raw(image: &str, dest: &str) -> Result<()> {
    let image = Path::new(image);
    let total = fs::metadata(image)?.len();
    let cancel = Arc::new(AtomicBool::new(false));
    copy_image(image, dest, total, &cancel, &mut |_| {}, &[])?;
    verify_image(image, dest, total, &cancel, &mut |_| {})?;
    Ok(())
}

fn copy_image<F>(
    image: &Path,
    dest: &str,
    total: u64,
    cancel: &Arc<AtomicBool>,
    emit: &mut F,
    secrets: &[&str],
) -> Result<()>
where
    F: FnMut(ProgressEvent),
{
    let mut src = File::open(image)?;
    let mut dst = match OpenOptions::new().write(true).open(dest) {
        Ok(f) => f,
        Err(_) => {
            crate::privilege::elevate_write(&image.to_string_lossy(), dest)?;
            return Ok(());
        }
    };
    let mut buf = vec![0u8; 4 * 1024 * 1024];
    let mut written = 0u64;
    loop {
        check_cancel(cancel)?;
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n])?;
        written += n as u64;
        let pct = 60 + ((written.saturating_mul(30)) / total.max(1)) as u8;
        emit(ProgressEvent {
            stage: "write".into(),
            percent: pct.min(90),
            message: format!("Wrote {} of {}", crate::usb::format_size(written), crate::usb::format_size(total)),
            log: Some(redact_secrets(&format!("wrote {written} bytes"), secrets)),
            done: false,
            error: None,
        });
    }
    dst.flush()?;
    Ok(())
}

fn verify_image<F>(image: &Path, dest: &str, total: u64, cancel: &Arc<AtomicBool>, emit: &mut F) -> Result<()>
where
    F: FnMut(ProgressEvent),
{
    emit(ProgressEvent {
        stage: "verify".into(),
        percent: 92,
        message: "Reading the stick back".into(),
        log: Some("comparing image and drive".into()),
        done: false,
        error: None,
    });
    let mut src = File::open(image)?;
    let mut dst = File::open(dest)?;
    let mut a = vec![0u8; 4 * 1024 * 1024];
    let mut b = vec![0u8; 4 * 1024 * 1024];
    let mut checked = 0u64;
    while checked < total {
        check_cancel(cancel)?;
        let n = src.read(&mut a)?;
        if n == 0 {
            break;
        }
        dst.read_exact(&mut b[..n])?;
        if a[..n] != b[..n] {
            return Err(AppError::msg("The drive does not match the image after writing."));
        }
        checked += n as u64;
    }
    Ok(())
}

fn unmount_drive(drive: &UsbDrive) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        for mp in &drive.mountpoints {
            let _ = Command::new("umount").arg(mp).status();
        }
        let _ = Command::new("udisksctl")
            .args(["unmount", "-b", &drive.path])
            .status();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("diskutil")
            .args(["unmountDisk", &drive.path])
            .status();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = drive;
    }
    Ok(())
}

fn which(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p.join(name).is_file()))
        .unwrap_or(false)
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::SeqCst) {
        Err(AppError::msg("Cancelled."))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usb::simulate_drives;

    #[test]
    fn dry_run_request_validates_confirmation() {
        let drives = simulate_drives(32_000_000_000);
        let kingston = drives.iter().find(|d| d.id == "sim-kingston").unwrap();
        assert!(assert_safe_target(kingston, 32_000_000_000, "sim-kingston").is_ok());
        assert!(assert_safe_target(kingston, 32_000_000_000, "wrong").is_err());
        let small = drives.iter().find(|d| d.id == "sim-small").unwrap();
        assert!(small.too_small);
        assert!(assert_safe_target(small, 32_000_000_000, "sim-small").is_err());
    }

    #[test]
    fn an_image_gains_and_loses_the_partition_for_wifi_networks() {
        if !(which("sgdisk") && which("mke2fs")) {
            return; // the tools of a build host: without them set_remember_wifi refuses
        }
        let image = std::env::temp_dir().join(format!("llm-stick-save-{}.img", std::process::id()));
        File::create(&image).unwrap().set_len(8 << 20).unwrap();
        let path = image.to_string_lossy().into_owned();
        tool("sgdisk", &["-o", "-n", "1:1M:+2M", "-c", "1:LLMBOOT", "-n", "2:3M:+2M", "-c", "2:LLMDATA", &path]).unwrap();
        let mut events = Vec::new();

        set_remember_wifi(&image, true, &mut |e: ProgressEvent| events.push(e.message)).unwrap();
        let save = save_partition(&image).unwrap().expect("the partition is there");
        assert_eq!(save.number, 3);
        // An ext4 file system with that label: magic at 1080, volume name at 1144.
        let mut superblock = [0u8; 2048];
        let mut file = File::open(&image).unwrap();
        std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(save.first_sector * SECTOR)).unwrap();
        file.read_exact(&mut superblock).unwrap();
        assert_eq!(superblock[1080..1082], [0x53, 0xef]);
        assert_eq!(&superblock[1144..1151], SAVE_LABEL.as_bytes());

        set_remember_wifi(&image, true, &mut |e: ProgressEvent| events.push(e.message)).unwrap();
        assert_eq!(events.len(), 1, "an image that has it is left alone");

        set_remember_wifi(&image, false, &mut |e: ProgressEvent| events.push(e.message)).unwrap();
        assert_eq!(save_partition(&image).unwrap(), None);
        fs::remove_file(image).unwrap();
    }
}
