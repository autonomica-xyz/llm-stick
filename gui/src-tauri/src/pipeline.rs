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
use std::io::{self, Read, Write};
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
    write_drive(&image, &drive, &cancel, &mut emit)?;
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

/// The drive is written and read back this much at a time.
const CHUNK: usize = 4 * 1024 * 1024;
/// What reads that go past the page cache are aligned to: a multiple of every sector size.
const BLOCK: usize = 4096;

/// How far the write of a drive is, in bytes of the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Written(u64),
    Verified(u64),
}

impl Progress {
    /// The line the elevated helper prints for the app that started it.
    pub fn line(self) -> String {
        match self {
            Self::Written(bytes) => format!("written {bytes}"),
            Self::Verified(bytes) => format!("verified {bytes}"),
        }
    }

    pub fn parse(line: &str) -> Option<Self> {
        let (what, bytes) = line.split_once(' ')?;
        let bytes = bytes.parse().ok()?;
        match what {
            "written" => Some(Self::Written(bytes)),
            "verified" => Some(Self::Verified(bytes)),
            _ => None,
        }
    }
}

fn write_drive<F>(image: &Path, drive: &UsbDrive, cancel: &AtomicBool, emit: &mut F) -> Result<()>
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
    let total = fs::metadata(image)?.len();
    if drive.size_bytes < total {
        return Err(AppError::msg("The USB drive is smaller than the image."));
    }
    let size = crate::usb::format_size;
    let share = |bytes: u64, of: u64| (bytes.min(total).saturating_mul(of) / total.max(1)) as u8;
    let mut logged = 0;
    let mut progress = |step: Progress| {
        let (stage, percent, message) = match step {
            Progress::Written(bytes) => {
                ("write", 60 + share(bytes, 30), format!("Wrote {} of {}", size(bytes), size(total)))
            }
            Progress::Verified(bytes) => {
                ("verify", 92 + share(bytes, 7), format!("Read back {} of {}", size(bytes), size(total)))
            }
        };
        // A line in the log for each percent, not for each chunk.
        let log = (percent != logged).then(|| message.clone());
        logged = percent;
        emit(ProgressEvent {
            stage: stage.into(),
            percent,
            message,
            log,
            done: false,
            error: None,
        });
    };
    match open_drive(&drive.path) {
        Ok(dst) => write_and_verify(image, dst, &drive.path, cancel, &mut progress),
        Err(AppError::Io(e)) if e.kind() == io::ErrorKind::PermissionDenied => {
            crate::privilege::elevate_write(&image.to_string_lossy(), &drive.path, cancel, &mut progress)
        }
        Err(e) => Err(e),
    }
}

/// The write as the elevated helper does it. Progress goes to stdout, a line for each chunk,
/// for the app that started the helper. Once nobody reads those lines (the app was closed, or
/// its user cancelled), the helper stops: it runs as root, where a signal from the app does
/// not reach it.
pub fn write_raw(image: &str, dest: &str) -> Result<()> {
    let cancel = AtomicBool::new(false);
    let mut out = io::stdout();
    let dst = open_drive(dest)?;
    write_and_verify(Path::new(image), dst, dest, &cancel, &mut |step| {
        if writeln!(out, "{}", step.line()).and_then(|()| out.flush()).is_err() {
            cancel.store(true, Ordering::SeqCst);
        }
    })
}

/// Opens the drive for the write.
fn open_drive(dest: &str) -> Result<File> {
    let dst = OpenOptions::new().write(true).open(dest)?;
    #[cfg(target_os = "linux")]
    lock_drive(&dst, Duration::from_secs(5))?;
    Ok(dst)
}

/// One writer at a time: the lock on the device node, which udev and stick/write-usb.sh take
/// as well. udev holds it for a moment whenever it looks at the drive, hence the wait.
#[cfg(target_os = "linux")]
fn lock_drive(dst: &File, wait: Duration) -> Result<()> {
    let until = std::time::Instant::now() + wait;
    loop {
        match dst.try_lock() {
            Ok(()) => return Ok(()),
            Err(fs::TryLockError::Error(e)) => return Err(e.into()),
            Err(fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                thread::sleep(Duration::from_millis(100));
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err(AppError::msg(
                    "Another program is writing to this drive. Let it finish, or stop it, and try again.",
                ));
            }
        }
    }
}

/// Writes `image` to the drive opened as `dst` and reads it back from `dest`, the path of the
/// same drive. `dst` stays open, and locked, until the drive has been read back.
fn write_and_verify(
    image: &Path,
    mut dst: File,
    dest: &str,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    copy_image(image, &mut dst, cancel, progress)?;
    verify_image(image, dest, cancel, progress)
}

fn copy_image(image: &Path, dst: &mut File, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<()> {
    let mut src = File::open(image)?;
    let mut buf = vec![0u8; CHUNK];
    let mut written = 0u64;
    loop {
        check_cancel(cancel)?;
        let n = read_full(&mut src, &mut buf)?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n])?;
        onto_the_drive(dst)?;
        written += n as u64;
        progress(Progress::Written(written));
    }
    Ok(())
}

/// Has the chunk just written reach the drive before the next one is handed over. Linux
/// otherwise takes it into RAM and calls it written. A stick takes a few MB a second, so an
/// image of tens of GB piles up there, the progress shown is that of the pile, and past the
/// kernel's limit for unwritten data every program that writes to any disk is held up.
#[cfg(target_os = "linux")]
fn onto_the_drive(dst: &File) -> io::Result<()> {
    dst.sync_data()
}

#[cfg(not(target_os = "linux"))]
fn onto_the_drive(_dst: &File) -> io::Result<()> {
    Ok(())
}

fn verify_image(image: &Path, dest: &str, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<()> {
    let mut src = File::open(image)?;
    let mut dst = open_to_read_back(dest)?;
    let mut ours = vec![0u8; CHUNK];
    // Reads past the page cache want an aligned buffer: that part of a slightly larger one.
    let mut spare = vec![0u8; CHUNK + BLOCK];
    let aligned = spare.as_ptr().align_offset(BLOCK);
    let theirs = &mut spare[aligned..aligned + CHUNK];
    let mut checked = 0u64;
    loop {
        check_cancel(cancel)?;
        let n = read_full(&mut src, &mut ours)?;
        if n == 0 {
            break;
        }
        // Whole blocks, for the same reason. What follows the image on the drive is not compared.
        let got = read_full(&mut dst, &mut theirs[..n.next_multiple_of(BLOCK)])?;
        if got < n || ours[..n] != theirs[..n] {
            return Err(AppError::msg("The drive does not match the image after writing."));
        }
        checked += n as u64;
        progress(Progress::Verified(checked));
    }
    Ok(())
}

/// Opens the drive to compare it with the image. On Linux the reads go to the drive itself:
/// through the page cache they would return the copy that the write left in RAM.
fn open_to_read_back(dest: &str) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
        if fs::metadata(dest)?.file_type().is_block_device() {
            options.custom_flags(libc::O_DIRECT);
        }
    }
    options.open(dest)
}

/// Reads until `buf` is full or the file ends.
fn read_full(file: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match file.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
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

pub(crate) fn check_cancel(cancel: &AtomicBool) -> Result<()> {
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

    /// An image of more than one chunk that does not end on a block, and a "drive" of that size.
    fn image_and_drive(name: &str) -> (PathBuf, PathBuf, Vec<u8>) {
        let stem = std::env::temp_dir().join(format!("llm-stick-{name}-{}", std::process::id()));
        let (image, drive) = (stem.with_extension("img"), stem.with_extension("drive"));
        let bytes: Vec<u8> = (0..CHUNK + 3 * BLOCK + 123).map(|i| (i % 251) as u8).collect();
        fs::write(&image, &bytes).unwrap();
        File::create(&drive).unwrap().set_len(bytes.len() as u64).unwrap();
        (image, drive, bytes)
    }

    #[test]
    fn a_drive_is_written_read_back_and_refused_when_it_differs() {
        let (image, drive, bytes) = image_and_drive("write");
        let dest = drive.to_string_lossy().into_owned();
        let cancel = AtomicBool::new(false);
        let mut steps = Vec::new();

        write_and_verify(&image, open_drive(&dest).unwrap(), &dest, &cancel, &mut |s| steps.push(s)).unwrap();
        assert!(fs::read(&drive).unwrap() == bytes);
        let total = bytes.len() as u64;
        assert_eq!(
            steps,
            [
                Progress::Written(CHUNK as u64),
                Progress::Written(total),
                Progress::Verified(CHUNK as u64),
                Progress::Verified(total),
            ]
        );

        // One byte of the last, partial block is not what was written.
        let mut damaged = bytes.clone();
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&drive, &damaged).unwrap();
        let refused = verify_image(&image, &dest, &cancel, &mut |_| {}).unwrap_err();
        assert_eq!(refused.to_string(), "The drive does not match the image after writing.");

        // A drive that ends one byte before the image does.
        fs::write(&drive, &bytes[..bytes.len() - 1]).unwrap();
        assert!(verify_image(&image, &dest, &cancel, &mut |_| {}).is_err());

        fs::remove_file(image).unwrap();
        fs::remove_file(drive).unwrap();
    }

    #[test]
    fn a_cancelled_write_stops_before_the_next_chunk() {
        let (image, drive, _) = image_and_drive("cancel");
        let dest = drive.to_string_lossy().into_owned();
        let cancel = AtomicBool::new(false);
        let mut steps = Vec::new();

        let stopped = write_and_verify(&image, open_drive(&dest).unwrap(), &dest, &cancel, &mut |s| {
            steps.push(s);
            cancel.store(true, Ordering::SeqCst);
        });
        assert_eq!(stopped.unwrap_err().to_string(), "Cancelled.");
        assert_eq!(steps, [Progress::Written(CHUNK as u64)]);

        fs::remove_file(image).unwrap();
        fs::remove_file(drive).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_drive_that_another_program_writes_to_is_refused() {
        let (image, drive, _) = image_and_drive("lock");
        let first = OpenOptions::new().write(true).open(&drive).unwrap();
        let second = OpenOptions::new().write(true).open(&drive).unwrap();

        lock_drive(&first, Duration::ZERO).unwrap();
        let refused = lock_drive(&second, Duration::ZERO).unwrap_err();
        assert!(refused.to_string().starts_with("Another program is writing to this drive."));
        drop(first);
        lock_drive(&second, Duration::ZERO).unwrap();

        fs::remove_file(image).unwrap();
        fs::remove_file(drive).unwrap();
    }
}
