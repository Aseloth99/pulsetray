fn main() {
    // PulseTray is started as administrator at times, and often lies in Downloads. The libraries it names itself come from
    // Windows' own folder only (a few that those load in turn, before our first line runs, still look next to the exe).
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    // the one for accounts is loaded when it is called: fpsaccess.rs then says where its own ones come from
    println!("cargo:rustc-link-arg-bins=/DELAYLOAD:netapi32.dll");
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    tauri_build::build()
}
