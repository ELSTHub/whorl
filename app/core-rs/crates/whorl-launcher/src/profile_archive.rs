//! Profile 目录归档、回收站压缩暂存与安全解压还原。
//!
//! - 移入回收站：`<home>/trash/<safe_id>.tar.gz`（跳过纯缓存目录与 symlink，原子写入后再删源目录）
//! - 恢复：安全解压 `<home>/trash/<safe_id>.tar.gz` → 同级临时目录 → 原子 `rename` 到 `profiles/<safe_id>`
//! - 彻底删除：清理 `profiles/<safe_id>` 与 `trash/<safe_id>.tar.gz`，绝不在 `archives/` 生成文件

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::Local;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use tar::{Archive, Builder, EntryType, Header};

use crate::launchargs::profile_dir;

pub const TRASH_DIR_NAME: &str = "trash";
pub const ARCHIVE_DIR_NAME: &str = "archives";
const ARCHIVE_TIME_LAYOUT: &str = "%Y%m%d-%H%M%S";
const MAX_ARCHIVE_ENTRIES: usize = 50_000;

/// 采集时整棵跳过的纯缓存目录（相对 profileDir，用 `/` 分隔）。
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

/// 安全目录/归档名（与 `crate::safe_name` 及历史 Go `sanitizeProfileName` 一致）。
#[must_use]
pub fn sanitize_profile_name(s: &str) -> String {
    crate::safe_name(s)
}

/// 回收站压缩包路径：`<home>/trash/<safe_id>.tar.gz`。
#[must_use]
pub fn trash_archive_path(home: &Path, window_id: &str) -> PathBuf {
    home.join(TRASH_DIR_NAME)
        .join(format!("{}.tar.gz", sanitize_profile_name(window_id)))
}

/// 回收站压缩包字节数；不存在或非普通文件时返回 `0`。
#[must_use]
pub fn trash_archive_bytes(home: &Path, window_id: &str) -> i64 {
    let p = trash_archive_path(home, window_id);
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_file() => i64::try_from(m.len()).unwrap_or(i64::MAX),
        _ => 0,
    }
}

/// 回收站条目占用字节数：优先压缩包大小，不存在时回退未压缩 `profiles/<id>`（兼容旧数据）。
#[must_use]
pub fn trash_stored_bytes(home: &Path, window_id: &str) -> i64 {
    let archive = trash_archive_path(home, window_id);
    if let Ok(m) = fs::symlink_metadata(archive)
        && m.is_file()
    {
        return i64::try_from(m.len()).unwrap_or(i64::MAX);
    }
    profile_info(&profile_dir(home, window_id)).1
}

fn is_archive_skip_dir(rel: &Path) -> bool {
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

fn temp_nonce() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

fn too_many_entries() -> io::Error {
    io::Error::other(format!(
        "profile 条目超过 {MAX_ARCHIVE_ENTRIES} 条，已中止归档"
    ))
}

fn write_tar_gz(src_dir: &Path, base: &str, dest_file: File, level: Compression) -> io::Result<()> {
    let bw = io::BufWriter::with_capacity(256 * 1024, dest_file);
    let gz = GzEncoder::new(bw, level);
    let mut tw = Builder::new(gz);
    let mut entries = 0usize;
    let mut stack: Vec<(PathBuf, PathBuf)> = vec![(src_dir.to_path_buf(), PathBuf::new())];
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
            let name = format!("{}/", tar_name(base, rel_display));
            h.set_cksum();
            tw.append_data(&mut h, &name, io::empty())?;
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
        entries += 1;
        if entries > MAX_ARCHIVE_ENTRIES {
            return Err(too_many_entries());
        }
        let mut h = Header::new_gnu();
        h.set_entry_type(EntryType::Regular);
        h.set_size(lmd.len());
        h.set_mode(mode);
        h.set_mtime(mtime);
        h.set_cksum();
        let mut src = File::open(&abs)?;
        tw.append_data(&mut h, tar_name(base, rel_display), &mut src)?;
    }
    let gz = tw.into_inner()?;
    let mut bw = gz.finish()?;
    bw.flush()?;
    let f = bw.into_inner().map_err(io::Error::from)?;
    f.sync_data()
}

fn open_timestamped_archive(dir: &Path, base: &str) -> io::Result<(PathBuf, File)> {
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

/// 兼容旧接口：把窗口 profile 目录打成 `<home>/archives/<base>-<stamp>.tar.gz`。
pub fn archive_window_profile(home: &Path, src_dir: &Path) -> Result<String, String> {
    let md = match fs::symlink_metadata(src_dir) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(format!("检查 profile 目录失败: {e}")),
    };
    if !md.is_dir() {
        return Err(format!("profile 路径不是目录: {}", src_dir.display()));
    }
    let archives_dir = home.join(ARCHIVE_DIR_NAME);
    fs::create_dir_all(&archives_dir).map_err(|e| format!("建 archives 目录失败: {e}"))?;
    let base = src_dir.file_name().map_or_else(
        || "unknown".to_string(),
        |s| s.to_string_lossy().into_owned(),
    );
    let (dest, file) = open_timestamped_archive(&archives_dir, &base).map_err(|e| e.to_string())?;
    match write_tar_gz(src_dir, &base, file, Compression::default()) {
        Ok(()) => Ok(dest.to_string_lossy().into_owned()),
        Err(e) => {
            let _ = fs::remove_file(&dest);
            Err(e.to_string())
        }
    }
}

/// 在同一目录下暂存完整 profile。只有 store 提交后才允许递归删除。
#[must_use]
pub struct PendingTrash {
    source: PathBuf,
    staged: Option<PathBuf>,
    archive: PathBuf,
    archive_bytes: Option<i64>,
}

impl PendingTrash {
    /// 提交后即使清理失败也保留完整归档，绝不从有可能已残缺的目录回滚。
    pub fn commit(mut self) -> (bool, i64) {
        let Some(staged) = self.staged.take() else {
            return (false, 0);
        };
        if let Err(e) = remove_profile_dir(&staged) {
            tracing::warn!(
                "软删已提交，清理暂存目录 {} 失败，已保留回收站归档: {e}",
                staged.display()
            );
        }
        (true, self.archive_bytes.unwrap_or_default())
    }
}

impl Drop for PendingTrash {
    fn drop(&mut self) {
        let Some(staged) = self.staged.take() else {
            return;
        };
        if self.source.try_exists().unwrap_or(true) {
            tracing::error!("软删回滚目标不可用，保留暂存目录 {}", staged.display());
            return;
        }
        if let Err(e) = fs::rename(&staged, &self.source) {
            tracing::error!("软删回滚失败，保留暂存目录 {}: {e}", staged.display());
            return;
        }
        if self.archive_bytes.is_some()
            && let Err(e) = fs::remove_file(&self.archive)
        {
            tracing::warn!("软删回滚清理压缩包 {} 失败: {e}", self.archive.display());
        }
    }
}

/// 先隔离源目录再压缩。调用方写入 deleted_at 成功后须调用 commit，否则原样改名回滚。
pub fn prepare_profile_trash(home: &Path, window_id: &str) -> Result<PendingTrash, String> {
    let safe_id = sanitize_profile_name(window_id);
    let mut pending = PendingTrash {
        source: profile_dir(home, window_id),
        staged: None,
        archive: trash_archive_path(home, window_id),
        archive_bytes: None,
    };
    match fs::symlink_metadata(&pending.archive) {
        Ok(_) => return Err("回收站归档已存在，拒绝覆盖".to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("检查回收站归档失败: {e}")),
    }
    let md = match fs::symlink_metadata(&pending.source) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(pending),
        Err(e) => return Err(format!("检查 profile 目录失败: {e}")),
    };
    if md.file_type().is_symlink() || !md.is_dir() {
        return Err(format!(
            "profile 路径不是普通目录: {}",
            pending.source.display()
        ));
    }
    let trash_dir = home.join(TRASH_DIR_NAME);
    fs::create_dir_all(&trash_dir).map_err(|e| format!("建回收站目录失败: {e}"))?;
    let token = format!(".{safe_id}-{}-{}", std::process::id(), temp_nonce());
    let staged = pending.source.with_file_name(format!("{token}.pending"));
    fs::rename(&pending.source, &staged).map_err(|e| format!("隔离 profile 目录失败: {e}"))?;
    pending.staged = Some(staged.clone());
    let tmp = trash_dir.join(format!("{token}.tmp.tar.gz"));
    let tmp_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("创建临时压缩包失败: {e}"))?;
    let result = write_tar_gz(&staged, &safe_id, tmp_file, Compression::fast())
        .and_then(|()| fs::metadata(&tmp))
        .and_then(|md| {
            // 同目录硬链接以原子方式发布完整文件，遇到并发创建的归档不会覆盖。
            fs::hard_link(&tmp, &pending.archive)?;
            Ok(i64::try_from(md.len()).unwrap_or(i64::MAX))
        });
    if let Err(e) = fs::remove_file(&tmp) {
        tracing::warn!("清理临时压缩包 {} 失败: {e}", tmp.display());
    }
    pending.archive_bytes = Some(result.map_err(|e| format!("生成回收站归档失败: {e}"))?);
    Ok(pending)
}

/// 无关联 store 的独立归档操作。
pub fn compress_profile_to_trash(home: &Path, window_id: &str) -> Result<(bool, i64), String> {
    Ok(prepare_profile_trash(home, window_id)?.commit())
}

fn validate_tar_rel(raw: &Path, expected_root: &str) -> Result<Option<PathBuf>, String> {
    let raw_s = raw.to_string_lossy();
    if raw_s.starts_with('/') || raw_s.starts_with('\\') || raw_s.contains(':') {
        return Err(format!("归档含非法绝对路径或盘符: {raw_s}"));
    }
    let normalized = raw_s.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(format!("归档含路径穿越片段: {raw_s}"));
        }
        parts.push(seg);
    }
    let Some((first, rest)) = parts.split_first() else {
        return Ok(None);
    };
    if *first != expected_root {
        return Err(format!(
            "归档根目录不匹配（期望 {expected_root}，实际 {first}）"
        ));
    }
    if rest.is_empty() {
        return Ok(None);
    }
    let mut out = PathBuf::new();
    for seg in rest {
        let comp_path = Path::new(seg);
        let mut comps = comp_path.components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(c)), None) => out.push(c),
            _ => return Err(format!("归档含非法路径片段: {raw_s}")),
        }
    }
    Ok(Some(out))
}

/// 将 `<home>/trash/<safe_id>.tar.gz` 安全解压还原到 `profiles/<safe_id>`（保留压缩包）。
///
/// 返回 `Ok(true)` 表示执行了解压还原（调用方在 store 事务成功后应再调 [`remove_trash_archive`]）；
/// 压缩包不存在返回 `Ok(false)`；目标已存在或归档含越界/symlink 条目时返回 `Err` 且不留残骸。
pub fn restore_profile_from_trash(home: &Path, window_id: &str) -> Result<bool, String> {
    let safe_id = sanitize_profile_name(window_id);
    let archive_path = trash_archive_path(home, window_id);
    match fs::symlink_metadata(&archive_path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("检查回收站压缩包失败: {e}")),
        Ok(m) if !m.is_file() => return Err("回收站归档不是普通文件".to_string()),
        Ok(_) => {}
    }
    let target_dir = profile_dir(home, window_id);
    if fs::symlink_metadata(&target_dir).is_ok() {
        return Err(format!(
            "目标 profile 目录已存在，拒绝覆盖: {}",
            target_dir.display()
        ));
    }
    let profiles_dir = home.join(crate::DIR_PROFILES);
    fs::create_dir_all(&profiles_dir).map_err(|e| format!("建 profiles 目录失败: {e}"))?;
    let tmp_dir = profiles_dir.join(format!(
        ".restore-{safe_id}-{}-{}",
        std::process::id(),
        temp_nonce()
    ));
    fs::create_dir_all(&tmp_dir).map_err(|e| format!("建临时还原目录失败: {e}"))?;

    let extract_res = (|| -> Result<(), String> {
        let file = File::open(&archive_path).map_err(|e| format!("打开回收站压缩包失败: {e}"))?;
        let reader = io::BufReader::with_capacity(256 * 1024, file);
        let mut archive = Archive::new(GzDecoder::new(reader));
        let mut entries = 0usize;
        for item in archive
            .entries()
            .map_err(|e| format!("读取回收站压缩包失败: {e}"))?
        {
            let mut entry = item.map_err(|e| format!("解析归档条目失败: {e}"))?;
            entries += 1;
            if entries > MAX_ARCHIVE_ENTRIES {
                return Err(format!("归档条目超过 {MAX_ARCHIVE_ENTRIES} 条，已中止还原"));
            }
            let entry_type = entry.header().entry_type();
            if !matches!(entry_type, EntryType::Directory | EntryType::Regular) {
                return Err(format!("归档含不允许的条目类型: {entry_type:?}"));
            }
            let raw_path = entry
                .path()
                .map_err(|e| format!("读取归档路径失败: {e}"))?
                .into_owned();
            let Some(rel) = validate_tar_rel(&raw_path, &safe_id)? else {
                continue;
            };
            let dest = tmp_dir.join(&rel);
            if entry_type == EntryType::Directory {
                fs::create_dir_all(&dest)
                    .map_err(|e| format!("创建还原目录 {} 失败: {e}", dest.display()))?;
            } else {
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("创建还原父目录 {} 失败: {e}", parent.display()))?;
                }
                let mut out = File::create(&dest)
                    .map_err(|e| format!("创建还原文件 {} 失败: {e}", dest.display()))?;
                io::copy(&mut entry, &mut out)
                    .map_err(|e| format!("写入还原文件 {} 失败: {e}", dest.display()))?;
            }
        }
        Ok(())
    })();

    if let Err(e) = extract_res {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp_dir, &target_dir) {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(format!("提交还原 profile 目录失败: {e}"));
    }
    Ok(true)
}

/// 删除 `<home>/trash/<safe_id>.tar.gz`，返回 `(是否原本存在, 释放字节数)`。
pub fn remove_trash_archive(home: &Path, window_id: &str) -> Result<(bool, i64), String> {
    let p = trash_archive_path(home, window_id);
    let bytes = match fs::symlink_metadata(&p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((false, 0)),
        Err(e) => return Err(format!("检查回收站压缩包失败: {e}")),
        Ok(m) if !m.is_file() => return Err(format!("回收站归档不是普通文件: {}", p.display())),
        Ok(m) => i64::try_from(m.len()).unwrap_or(i64::MAX),
    };
    fs::remove_file(&p).map_err(|e| format!("删除回收站压缩包失败: {e}"))?;
    Ok((true, bytes))
}

/// 彻底清理窗口的本地磁盘数据（`profiles/<safe_id>` 与 `trash/<safe_id>.tar.gz`），绝不写 `archives/`。
///
/// 返回总共释放的字节数。
pub fn purge_window_artifacts(home: &Path, window_id: &str) -> Result<i64, String> {
    let dir = profile_dir(home, window_id);
    let (dir_existed, dir_sz) = profile_info(&dir);
    remove_profile_dir(&dir)?;
    let (arch_existed, arch_sz) = remove_trash_archive(home, window_id)?;
    let mut freed = 0i64;
    if dir_existed {
        freed = freed.saturating_add(dir_sz);
    }
    if arch_existed {
        freed = freed.saturating_add(arch_sz);
    }
    Ok(freed)
}

/// 目录里普通文件的总字节（不跟 symlink，读不到的按 0 计）。
#[must_use]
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
                total = total.saturating_add(i64::try_from(m.len()).unwrap_or(i64::MAX));
            }
        }
    }
    total
}

/// `(目录是否存在, 普通文件总字节)`。
#[must_use]
pub fn profile_info(profile_dir: &Path) -> (bool, i64) {
    match fs::metadata(profile_dir) {
        Ok(m) if m.is_dir() => (true, dir_bytes(profile_dir)),
        _ => (false, 0),
    }
}

/// 删除 profile 目录，返回是否已确实不存在。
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

/// 毫秒时间戳（仅测试里用到 SystemTime 的辅助，避免 dead_code 警告）。
#[allow(dead_code)]
#[must_use]
pub fn _unused_now() -> Option<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
}
