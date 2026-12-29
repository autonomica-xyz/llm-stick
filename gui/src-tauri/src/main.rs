#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--write-helper") {
        std::process::exit(llm_stick_gui_lib::run_write_helper(&args));
    }
    llm_stick_gui_lib::run()
}
