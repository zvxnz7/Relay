fn main() {
    println!("cargo:rerun-if-env-changed=RELAY_UPDATE_REPOSITORY");
    println!("cargo:rerun-if-env-changed=RELAY_UPDATE_PUBLIC_KEY");
    tauri_build::build()
}
