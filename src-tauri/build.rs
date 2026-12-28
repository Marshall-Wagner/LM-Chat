fn main() {
    // Tauri does not do this for the icons, so a new one would not get into the program.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
