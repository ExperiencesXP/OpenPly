// No console window in release builds on Windows.
#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

fn main() {
    // An installed app is also the Ply Link host: a browser starts it with the calling extension as
    // an argument, and it then speaks native messaging and never opens a window.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if openply_link::host::started_by_browser(&args) {
        if let Err(error) = openply_link::host::serve() {
            eprintln!("the Ply Link host failed: {error}");
            std::process::exit(1);
        }
        return;
    }
    openply_app::run();
}
