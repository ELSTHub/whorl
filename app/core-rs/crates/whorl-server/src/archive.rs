//! 删除窗口前的 profile 归档（Go `archive.go`）。
//!
//! 归档形态：`<home>/archives/<id>-<yyyyMMdd-HHmmss>.tar.gz`；tar 内路径保持 `<profileDir 名>/...`。
//! 跳过纯缓存目录、不跟 symlink、单文件 > 256 MiB 跳过、总条目 > 50000 中止。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::Local;
use flate2::Compression;
use flate2::write::GzEncoder;
use tar::{Builder, EntryType, Header};

pub const ARCHIVE_DIR_NAME: &str = "archives";
const ARCHIVE_TIME_LAYOUT: &str = "%Y%m%d-%H%M%S";
const MAX_ARCHIVE_FILE: u64 = 256 << 20;
const MAX_ARCHIVE_ENTRIES: usize = 50000;

/// 采集时整棵跳过的缓存目录（相对 profileDir，用 `/` 分隔）。
pub const ARCHIVE_SKIP_DIRS: &[&str] = &[
    "Default/Cache",
    "Default/Code Cache",
    "Default/GPUCache",
    "Default/DawnGraphiteCache",
    "Default/DawnWebGPUCache",
    "Default/Shared Dictionary/cache",
    "Default/optimization_guide_model_store",
    "GPUPersistentCache",
    "GraphiteDawnCache",
    "ShaderCache",
    "GrShaderCache",
    "component_crx_cache",
];

fn is_archive_skip_dir(rel: &Path) -> bool {
    // Go 用 filepath.ToSlash(rel) 比对；Windows 上 Path::display 是反斜杠，先归一成 `/`。
    let s = rel.to_string_lossy().replace('\\', "/");
    ARCHIVE_SKIP_DIRS.iter().any(|skip| *skip == s)
}

fn tar_name(base: &str, rel: &Path) -> String {
    if rel.as_os_str() == "." {
        return base.to_string();
    }
    let r = rel.to_string_lossy().replace('\\', "/");
    format!("{base}/{r}")
}

/// 以 O_EXCL 建归档文件；同一秒内重名时退化成 `-1`、`-2` 后缀。
fn open_archive_file(dir: &Path, base: &str) -> io::Result<(PathBuf, File)> {
    let stamp = Local::now().format(ARCHIVE_TIME_LAYOUT).to_string();
    for i in 0..100u32 {
        let name = if i == 0 {
            format!("{base}-{stamp}.tar.gz")
        } else {
            format!("{base}-{stamp}-{i}.tar.gz")
        };
        let p = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(f) => return Ok((p, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(io::Error::new(e.kind(), format!("建归档文件失败: {e}")));
            }
        }
    }
    Err(io::Error::other(format!(
        "同一秒内归档重名过多: {base}-{stamp}"
    )))
}

fn too_many_entries() -> io::Error {
    io::Error::other(format!(
        "profile 条目超过 {MAX_ARCHIVE_ENTRIES} 条，已中止归档"
    ))
}

/// Go `archiveWindowProfile`：把窗口 profile 目录打成 tar.gz，返回归档文件的绝对路径。
/// profile 目录不存在时返回 `Ok("")`。
pub fn archive_window_profile(home: &Path, profile_dir: &Path) -> Result<String, String> {
    let md = match fs::symlink_metadata(profile_dir) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(format!("检查 profile 目录失败: {e}")),
    };
    if !md.is_dir() {
        return Err(format!("profile 路径不是目录: {}", profile_dir.display()));
    }
    let archives_dir = home.join(ARCHIVE_DIR_NAME);
    if let Err(e) = fs::create_dir_all(&archives_dir) {
        return Err(format!("建 archives 目录失败: {e}"));
    }
    let base = profile_dir.file_name().map_or_else(
        || "unknown".to_string(),
        |s| s.to_string_lossy().into_owned(),
    );
    let (dest, file) = match open_archive_file(&archives_dir, &base) {
        Ok(x) => x,
        Err(e) => return Err(e.to_string()),
    };
    let gz = GzEncoder::new(file, Compression::default());
    let mut tw = Builder::new(gz);

    let result = (|| -> io::Result<()> {
        let mut entries = 0usize;
        // 显式栈遍历（不跟 symlink，对应 filepath.WalkDir）。
        let mut stack: Vec<(PathBuf, PathBuf)> = vec![(profile_dir.to_path_buf(), PathBuf::new())];
        while let Some((abs, rel)) = stack.pop() {
            let lmd = fs::symlink_metadata(&abs)?;
            let ft = lmd.file_type();
            if ft.is_symlink() {
                continue;
            }
            let rel_display = if rel.as_os_str().is_empty() {
                Path::new(".")
            } else {
                rel.as_path()
            };
            if ft.is_dir() && rel_display != Path::new(".") && is_archive_skip_dir(rel_display) {
                tracing::info!("[whorl] 归档：跳过缓存目录 {}", rel_display.display());
                continue;
            }
            let mtime = lmd
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                lmd.permissions().mode() & 0o7777
            };
            #[cfg(not(unix))]
            let mode = if ft.is_dir() { 0o755u32 } else { 0o644u32 };
            if ft.is_dir() {
                entries += 1;
                if entries > MAX_ARCHIVE_ENTRIES {
                    return Err(too_many_entries());
                }
                let mut h = Header::new_gnu();
                h.set_entry_type(EntryType::Directory);
                h.set_size(0);
                h.set_mode(mode);
                h.set_mtime(mtime);
                let name = format!("{}/", tar_name(&base, rel_display));
                h.set_path(&name)?;
                h.set_cksum();
                tw.append(&h, io::empty())?;
                // 以排好的顺序压栈（pop 时按字典序）。
                let mut children: Vec<(PathBuf, PathBuf)> = Vec::new();
                for ent in fs::read_dir(&abs)? {
                    let ent = ent?;
                    let name = ent.file_name();
                    let child_rel = if rel.as_os_str().is_empty() {
                        PathBuf::from(&name)
                    } else {
                        rel.join(&name)
                    };
                    children.push((ent.path(), child_rel));
                }
                children.sort_by(|a, b| b.0.cmp(&a.0));
                stack.extend(children);
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let size = lmd.len();
            if size > MAX_ARCHIVE_FILE {
                tracing::info!(
                    "[whorl] 归档：跳过超限文件 {}（{size} 字节 > {MAX_ARCHIVE_FILE}）",
                    rel_display.display()
                );
                continue;
            }
            entries += 1;
            if entries > MAX_ARCHIVE_ENTRIES {
                return Err(too_many_entries());
            }
            let mut h = Header::new_gnu();
            h.set_entry_type(EntryType::Regular);
            h.set_size(size);
            h.set_mode(mode);
            h.set_mtime(mtime);
            h.set_path(tar_name(&base, rel_display))?;
            h.set_cksum();
            let mut src = File::open(&abs)?;
            tw.append(&h, &mut src)?;
        }
        Ok(())
    })();

    let finish = |tw: Builder<GzEncoder<File>>| -> io::Result<()> {
        let gz = tw.into_inner()?;
        let mut f = gz.finish()?;
        f.flush()
    };
    match result.and_then(|()| finish(tw)) {
        Ok(()) => {
            let note = "（条目已写入，跳过缓存目录与 symlink）";
            tracing::info!("[whorl] 归档 → {} {note}", dest.display());
            Ok(dest.to_string_lossy().into_owned())
        }
        Err(e) => {
            let _ = fs::remove_file(&dest);
            Err(e.to_string())
        }
    }
}

/// Go `dirBytes`：目录里普通文件的总字节（不跟 symlink，读不到的按 0 计）。
pub fn dir_bytes(root: &Path) -> i64 {
    let mut total = 0i64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_dir() {
                stack.push(ent.path());
            } else if ft.is_file()
                && let Ok(m) = ent.metadata()
            {
                total += i64::try_from(m.len()).unwrap_or(i64::MAX);
            }
        }
    }
    total
}

/// Go `profileInfo`：(目录是否存在, 普通文件总字节)。
pub fn profile_info(profile_dir: &Path) -> (bool, i64) {
    match fs::metadata(profile_dir) {
        Ok(m) if m.is_dir() => (true, dir_bytes(profile_dir)),
        _ => (false, 0),
    }
}

/// Go `removeProfileDir`：删掉 profile 目录，返回是否已确实不存在。
pub fn remove_profile_dir(profile_dir: &Path) -> Result<bool, String> {
    if let Err(e) = fs::remove_dir_all(profile_dir)
        && e.kind() != io::ErrorKind::NotFound
    {
        return Err(e.to_string());
    }
    match fs::symlink_metadata(profile_dir) {
        Ok(_) => Err(format!("目录仍然存在: {}", profile_dir.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e.to_string()),
    }
}

/// Go `sanitizeProfileName`。
pub fn sanitize_profile_name(s: &str) -> String {
    if s.is_empty() {
        return "unknown".to_string();
    }
    s.chars()
        .map(|r| {
            if r.is_ascii_alphanumeric() || r == '-' || r == '_' {
                r
            } else {
                '_'
            }
        })
        .collect()
}

/// 毫秒时间戳（仅测试里用到 SystemTime 的辅助，避免 dead_code 警告）。
#[allow(dead_code)]
pub fn _unused_now() -> Option<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
}
