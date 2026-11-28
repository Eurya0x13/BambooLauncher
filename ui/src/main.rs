fn main() {
    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new(
            bamboo_core::minecraft::launch::vulkan::PROBE_ARGUMENT,
        ))
    {
        if let Err(error) = bamboo_core::minecraft::launch::vulkan::write_probe_result() {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        return;
    }
    bamboo_ui::run_desktop();
}
