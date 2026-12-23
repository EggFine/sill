use neo_winres::{WinResConfig, emit_windows_resources};

fn main() {
    let config =
        WinResConfig::new("sill", "EggFine.Sill", "Sill", "Sill").with_icon_path("assets/icon.ico");
    emit_windows_resources(&config);
    // The words are read into the program by a macro, which Cargo cannot see.
    println!("cargo:rerun-if-changed=locales");
}
