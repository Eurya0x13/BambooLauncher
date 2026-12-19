use super::*;
use std::io::Write;

#[test]
fn preflight_marks_uncertainty_and_does_not_flag_ordinary_mods() {
    assert_eq!(
        preview(["mods/example.jar"]),
        [tr!(
            "清单无法确认所有原生库及图形要求。安装后请在「工具 → 实例健康检查」中核对。"
        )]
    );
    assert_eq!(
        preview([
            "natives-windows.jar",
            "natives-linux-amd64.jar",
            "VulkanMod-1.jar"
        ])
        .len(),
        4
    );
}

#[test]
fn installed_uses_elf_headers_and_ignores_disabled_mods() {
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, arch: &[u8]| {
        let mut jar = zip::ZipWriter::new(File::create(directory.path().join(name)).unwrap());
        for &cpu in arch {
            jar.start_file(
                format!("arm64/{cpu}.so"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            let mut header = [0u8; 20];
            header[..6].copy_from_slice(b"\x7fELF\x02\x01");
            header[18] = cpu;
            jar.write_all(&header).unwrap();
        }

        jar.finish().unwrap();
    };
    write("multi.jar", &[62, 183]);
    write("old.jar.disabled", &[62]);
    write("wrong.jar", &[62]);
    let findings = installed(directory.path());
    assert_eq!(findings.len(), 1);
    assert!(findings[0].ends_with("wrong.jar"));
}
