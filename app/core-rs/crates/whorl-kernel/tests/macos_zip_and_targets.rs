//! macOS `.zip` 权限/相对符号链接恢复、`kernel_root_dir_from_exec` 与目标维度清单筛选测试。

use std::fs;
use std::io::Write;
use std::path::Path;

use whorl_kernel::{
    TARGET_MACOS_ARM64, TARGET_MACOS_X64, current_target, entries, entries_for_target, extract_zip,
    kernel_root_dir_from_exec, lookup,
};

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// 构造最小 store（method=0）zip，精确控制 unix mode（含 `0o120000` 符号链接类型位）。
/// `zip` 9 的 `unix_permissions` 会掩掉类型位，手写头才能保证 `0o120777` 原样落进 external_attr。
fn write_raw_zip(path: &Path, entries_in: &[(String, Vec<u8>, u32)]) {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data, mode) in entries_in {
        let name_b = name.as_bytes();
        let crc = crc32(data);
        let offset = out.len() as u32;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_b);
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&0x0314u16.to_le_bytes()); // unix host
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&(mode << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_b);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    let n = entries_in.len() as u16;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    let mut f = fs::File::create(path).unwrap();
    f.write_all(&out).unwrap();
    f.sync_all().unwrap();
}

const MAC_DIR: &str = "aliasmode-chromium-159.0.8154.34-macos-arm64";
const MAC_EXEC: &str = "Chromium.app/Contents/MacOS/Chromium";

#[test]
fn macos_zip_restores_exec_mode_and_relative_symlinks_two_phase() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("mac.zip");
    let root = format!("{MAC_DIR}/Chromium.app/Contents");
    let framework = format!("{root}/Frameworks/Chromium Framework.framework");
    // 故意把 symlink 放在目标文件之前，验证两阶段先解文件再建链接。
    let entries_zip = vec![
        (
            format!("{framework}/Versions/Current"),
            b"A".to_vec(),
            0o120777,
        ),
        (
            format!("{framework}/Chromium Framework"),
            b"Versions/Current/Chromium Framework".to_vec(),
            0o120777,
        ),
        (
            format!("{framework}/Versions/A/Chromium Framework"),
            b"macho-framework-binary".to_vec(),
            0o100755,
        ),
        (
            format!("{root}/MacOS/Chromium"),
            b"macho-main-binary".to_vec(),
            0o100755,
        ),
    ];
    write_raw_zip(&zip_path, &entries_zip);
    let dest_parent = tmp.path().join("out");
    let top = extract_zip(&zip_path, &dest_parent).expect("extract macOS zip");
    assert_eq!(top.file_name().unwrap().to_string_lossy(), MAC_DIR);

    let main_exec = top.join(MAC_EXEC);
    assert!(main_exec.is_file());
    assert_eq!(fs::read(&main_exec).unwrap(), b"macho-main-binary");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let perm = fs::metadata(&main_exec).unwrap().permissions().mode();
        assert_ne!(perm & 0o100, 0, "owner +x 必须保留: {perm:o}");
        assert_eq!(perm & 0o600, 0o600, "owner 可读写: {perm:o}");

        let link1 = top.join(
            "Chromium.app/Contents/Frameworks/Chromium Framework.framework/Chromium Framework",
        );
        let md1 = fs::symlink_metadata(&link1).unwrap();
        assert!(md1.file_type().is_symlink(), "应创建符号链接");
        assert_eq!(
            fs::read_link(&link1).unwrap().to_string_lossy(),
            "Versions/Current/Chromium Framework"
        );
        // 穿透两级相对链接读到真实二进制内容。
        assert_eq!(fs::read(&link1).unwrap(), b"macho-framework-binary");

        let cur = top
            .join("Chromium.app/Contents/Frameworks/Chromium Framework.framework/Versions/Current");
        assert!(fs::symlink_metadata(&cur).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_link(&cur).unwrap().to_string_lossy(), "A");
    }
}

#[cfg(unix)]
#[test]
fn macos_zip_rejects_escaping_and_absolute_symlinks() {
    // 1) 逃逸出解压目录的相对链接
    let tmp1 = tempfile::tempdir().unwrap();
    let z1 = tmp1.path().join("bad_rel.zip");
    write_raw_zip(
        &z1,
        &[
            (
                format!("{MAC_DIR}/a/b/link"),
                b"../../../../outside".to_vec(),
                0o120777,
            ),
            (format!("{MAC_DIR}/bin/chrome"), b"bin".to_vec(), 0o100755),
        ],
    );
    let err = extract_zip(&z1, &tmp1.path().join("dest")).expect_err("逃逸 symlink 必须拒绝");
    assert!(err.to_string().contains("逃逸"), "unexpected: {err}");
    let leftovers: Vec<_> = fs::read_dir(tmp1.path().join("dest"))
        .unwrap()
        .flatten()
        .collect();
    assert!(leftovers.is_empty(), "失败时临时解压目录必须清理");

    // 2) 绝对路径链接
    let tmp2 = tempfile::tempdir().unwrap();
    let z2 = tmp2.path().join("abs.zip");
    write_raw_zip(
        &z2,
        &[
            (format!("{MAC_DIR}/link"), b"/etc/passwd".to_vec(), 0o120777),
            (format!("{MAC_DIR}/bin/chrome"), b"bin".to_vec(), 0o100755),
        ],
    );
    let err2 = extract_zip(&z2, &tmp2.path().join("dest")).expect_err("绝对路径 symlink 必须拒绝");
    assert!(err2.to_string().contains("符号链接"), "unexpected: {err2}");
}

#[test]
fn kernel_root_dir_from_exec_handles_app_bundles_and_plain_bins() {
    let root = Path::new("/opt/kernels/aliasmode-chromium-159.0.8154.34-macos-arm64");
    assert_eq!(
        kernel_root_dir_from_exec(&root.join(MAC_EXEC)),
        root.to_path_buf()
    );
    assert_eq!(
        kernel_root_dir_from_exec(
            &root.join("Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing")
        ),
        root.to_path_buf()
    );
    assert_eq!(
        kernel_root_dir_from_exec(Path::new("/x/ver123/Custom.app/Contents/MacOS/Custom")),
        Path::new("/x/ver123").to_path_buf()
    );
    assert_eq!(
        kernel_root_dir_from_exec(Path::new("/x/ver123/chrome.exe")),
        Path::new("/x/ver123").to_path_buf()
    );
    assert_eq!(
        kernel_root_dir_from_exec(Path::new("chrome")),
        Path::new(".").to_path_buf()
    );
}

#[test]
fn entries_for_target_and_lookup_distinguish_macos_arches() {
    let arm = entries_for_target(TARGET_MACOS_ARM64);
    assert_eq!(arm.len(), 1);
    assert_eq!(arm[0].target, TARGET_MACOS_ARM64);
    assert_eq!(arm[0].arch, "arm64");
    assert!(arm[0].dir_name.ends_with("macos-arm64"));

    let x64 = entries_for_target(TARGET_MACOS_X64);
    assert_eq!(x64.len(), 1);
    assert_eq!(x64[0].target, TARGET_MACOS_X64);
    assert_eq!(x64[0].arch, "x64");

    assert_eq!(entries_for_target("windows-x64").len(), 1);
    assert!(entries_for_target("").is_empty());

    // entries() 与 current_target() 对齐：macOS 上只会有当前架构那一条。
    let cur = entries();
    assert_eq!(cur.len(), 1, "同一平台架构只应列 1 条");
    let l = lookup("159.0.8154.34").expect("lookup current version");
    assert_eq!(l.target, current_target(), "lookup 优先命中当前构建目标");
}
