use crate::error::{AppError, Result};
use crate::pipeline::Progress;
use std::env;
use std::io::Write;
use std::process::Command;
use std::sync::atomic::AtomicBool;

/// Re-run a raw write with OS elevation when the current process cannot open the device.
/// On Linux the helper's progress is passed on and `cancel` stops it; elsewhere this returns
/// when the helper is done.
pub fn elevate_write(
    image: &str,
    device: &str,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    let exe = env::current_exe()?;
    let exe = exe.to_string_lossy().to_string();
    #[cfg(target_os = "linux")]
    {
        let mut helper = Command::new(if which("pkexec") { "pkexec" } else { "sudo" });
        helper.args([&exe, "--write-helper", image, device]);
        follow_helper(helper, cancel, progress)
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (cancel, progress);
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

/// Runs the elevated helper and passes on the progress it prints. The helper runs as root,
/// where a signal from here does not reach it, so cancelling is closing the pipe it prints
/// to: it stops at its next line.
#[cfg(target_os = "linux")]
fn follow_helper(mut helper: Command, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<()> {
    use std::io::{BufRead, BufReader};
    use std::sync::atomic::Ordering;

    let mut child = helper.stdout(std::process::Stdio::piped()).spawn()?;
    let mut failure = None;
    for line in BufReader::new(child.stdout.take().expect("stdout is piped")).lines() {
        let Ok(line) = line else { break };
        if let Some(step) = Progress::parse(&line) {
            progress(step);
        } else if let Some(message) = line.strip_prefix("error ") {
            failure = Some(message.to_string());
        }
        if cancel.load(Ordering::SeqCst) {
            break;
        }
    }
    let status = child.wait()?;
    crate::pipeline::check_cancel(cancel)?;
    if status.success() {
        return Ok(());
    }
    // No word from the helper: it was not started.
    Err(AppError::msg(failure.unwrap_or_else(|| {
        "Administrator permission was not granted for the USB write.".into()
    })))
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
            // For the app, which shows it, and for whoever runs the helper by hand.
            let _ = writeln!(std::io::stdout(), "error {e}");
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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    use std::time::Duration;

    fn helper(script: &str) -> Command {
        let mut sh = Command::new("sh");
        sh.args(["-c", script]);
        sh
    }

    #[test]
    fn the_progress_of_the_helper_is_passed_on_and_its_error_shown() {
        let mut steps = Vec::new();
        let cancel = AtomicBool::new(false);
        let script = "echo 'written 4096'; echo 'verified 4096'; echo 'error The drive does not match.'; exit 1";

        let failed = follow_helper(helper(script), &cancel, &mut |s| steps.push(s)).unwrap_err();
        assert_eq!(steps, [Progress::Written(4096), Progress::Verified(4096)]);
        assert_eq!(failed.to_string(), "The drive does not match.");

        follow_helper(helper("echo 'written 1'"), &cancel, &mut |_| {}).unwrap();
        let refused = follow_helper(helper("exit 126"), &cancel, &mut |_| {}).unwrap_err();
        assert_eq!(refused.to_string(), "Administrator permission was not granted for the USB write.");
    }

    #[test]
    fn cancelling_stops_a_helper_that_cannot_be_signalled() {
        // A helper that goes on for as long as somebody reads what it prints.
        let endless = "while echo 'written 1'; do :; done";
        let (done, result) = mpsc::channel();
        std::thread::spawn(move || {
            let cancel = AtomicBool::new(false);
            let stopped = follow_helper(helper(endless), &cancel, &mut |_| cancel.store(true, Ordering::SeqCst));
            let _ = done.send(stopped.unwrap_err().to_string());
        });
        // follow_helper returns once the helper is gone; left running, this times out.
        assert_eq!(result.recv_timeout(Duration::from_secs(60)).unwrap(), "Cancelled.");
    }
}
