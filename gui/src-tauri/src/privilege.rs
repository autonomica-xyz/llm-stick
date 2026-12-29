use crate::error::{AppError, Result};
use std::env;
use std::process::Command;

/// Re-run a raw write with OS elevation when the current process cannot open the device.
pub fn elevate_write(image: &str, device: &str) -> Result<()> {
    let exe = env::current_exe()?;
    let exe = exe.to_string_lossy().to_string();
    #[cfg(target_os = "linux")]
    {
        let status = if which("pkexec") {
            Command::new("pkexec")
                .args([&exe, "--write-helper", image, device])
                .status()?
        } else {
            Command::new("sudo")
                .args([&exe, "--write-helper", image, device])
                .status()?
        };
        if status.success() {
            Ok(())
        } else {
            Err(AppError::msg(
                "Administrator permission was not granted for the USB write.",
            ))
        }
    }
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "do shell script quoted form of \"{}\" & \" --write-helper \" & quoted form of \"{}\" & \" \" & quoted form of \"{}\" with administrator privileges",
            exe.replace('\\', "\\\\").replace('"', "\\\""),
            image.replace('\\', "\\\\").replace('"', "\\\""),
            device.replace('\\', "\\\\").replace('"', "\\\"")
        );
        let status = Command::new("osascript").args(["-e", &script]).status()?;
        if status.success() {
            return Ok(());
        }
        return Err(AppError::msg(
            "Administrator permission was not granted for the USB write.",
        ));
    }
    #[cfg(target_os = "windows")]
    {
        let status = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "Start-Process -FilePath '{}' -ArgumentList '--write-helper','{}','{}' -Verb RunAs -Wait",
                    exe.replace('\'', "''"),
                    image.replace('\'', "''"),
                    device.replace('\'', "''")
                ),
            ])
            .status()?;
        if status.success() {
            return Ok(());
        }
        return Err(AppError::msg(
            "Administrator permission was not granted for the USB write.",
        ));
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (image, device, exe);
        Err(AppError::msg("Privilege elevation is not supported on this OS"))
    }
}

pub fn run_write_helper(args: &[String]) -> i32 {
    // args: binary --write-helper IMAGE DEVICE
    if args.len() < 4 {
        eprintln!("usage: llm-stick --write-helper IMAGE DEVICE");
        return 2;
    }
    let image = &args[2];
    let device = &args[3];
    match crate::pipeline::write_raw(image, device) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[cfg(target_os = "linux")]
fn which(name: &str) -> bool {
    env::var_os("PATH")
        .map(|paths| env::split_paths(&paths).any(|p| p.join(name).is_file()))
        .unwrap_or(false)
}
