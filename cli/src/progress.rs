use std::{
    io::{self, IsTerminal, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

struct Spinner {
    done: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Drop for Spinner {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Runs `work` while `message` shows on stderr: an animated line on a
/// terminal, one plain line otherwise. Resolving packages downloads the
/// framework and its dependencies, which can take a while.
pub fn with_progress<T>(message: &str, work: impl FnOnce() -> T) -> T {
    if !io::stderr().is_terminal() {
        eprintln!("{message}...");
        return work();
    }
    let done = Arc::new(AtomicBool::new(false));
    let handle = {
        let done = Arc::clone(&done);
        let message = message.to_owned();
        thread::spawn(move || {
            let mut stderr = io::stderr();
            let mut frame = 0;
            while !done.load(Ordering::Relaxed) {
                let _ = write!(stderr, "\r{} {message}", FRAMES[frame % FRAMES.len()]);
                let _ = stderr.flush();
                frame += 1;
                thread::sleep(Duration::from_millis(80));
            }
            let _ = write!(stderr, "\r\x1b[2K");
            let _ = stderr.flush();
        })
    };
    let _spinner = Spinner {
        done,
        handle: Some(handle),
    };
    work()
}
