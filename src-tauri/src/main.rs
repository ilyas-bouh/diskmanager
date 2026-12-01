// Release builds are GUI apps; without this Windows also opens a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    diskmanager_lib::run()
}
