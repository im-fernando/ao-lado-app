//! Chama um programa do Windows, sem janela e com prazo.

use std::{
    io::Read,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MAX_TEXT: u64 = 2 * 1024 * 1024;

/// `None`: não abriu, passou do prazo ou terminou com erro.
pub fn output(program: &str, args: &[&str], limit: Duration) -> Option<String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    // Numa linha própria: cano cheio travaria o programa, e o prazo não o alcançaria.
    let reader = child.stdout.take().map(|pipe| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.take(MAX_TEXT).read_to_end(&mut bytes);
            bytes
        })
    })?;
    let start = Instant::now();
    let done = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let bytes = reader.join().ok()?;
    done.then(|| String::from_utf8_lossy(&bytes).into_owned())
}
