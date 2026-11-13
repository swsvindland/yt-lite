//! Blocking core calls (network, SQLite) run on worker threads; the GTK main
//! thread awaits their results.

use std::future::Future;

/// Runs `f` on a new thread and resolves with its result on the main loop.
/// A thread per call: some calls block for minutes (sign-in, downloads),
/// which would starve a small shared pool.
pub fn run<T, F>(f: F) -> impl Future<Output = T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (tx, rx) = async_channel::bounded(1);
    std::thread::Builder::new()
        .name("yt-lite-worker".into())
        .spawn(move || {
            let _ = tx.send_blocking(f());
        })
        .expect("starting a worker thread");
    async move { rx.recv().await.expect("a worker thread panicked") }
}

/// Spawns a future on the GTK main loop.
pub fn spawn<F: Future<Output = ()> + 'static>(f: F) {
    gtk::glib::spawn_future_local(f);
}
