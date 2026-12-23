//! fontconfig 屏蔽配置的落盘与按簇排除缓存（Go `fcshield.go` 的 `WriteFcShieldWithEnv` /
//! `fcclasscache.go`）。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::error::InjectError;
use crate::fcprobe::fc_measure_env;
use crate::fcshield::{
    FC_CACHE_DIR_NAME, FC_CLASS_CACHE_FILE_NAME, FC_CLASS_CACHE_VERSION, FC_SHIELD_FILE_NAME,
    FcClassResult, FcEnvPruneOption, FcProbeFace, FcShield, fc_allocate, fc_claim_env_names,
    fc_claim_families, fc_class_key, fc_converge_by_class, fc_fallback_anchor_path,
    fc_match_resolve, fc_prune_by_env_absent, fc_reject_paths, fc_rejects_with_landing,
    fc_render_xml, fc_shuffle, mark_kept, mark_reserved, mark_reserved_class,
};
use crate::xmlcheck::validate_fontconfig_xml;

/// `FcEnvContext`：在同源环境下量一次基线所需的上下文。
#[derive(Debug, Clone, Default)]
pub struct FcEnvContext {
    /// chrome 可执行文件；空则跳过基线测量。
    pub kernel_path: String,
    /// 窗口自己的环境（`K=V` 行）。
    pub env: Vec<String>,
    /// 额外参数（补 `--lang=<locale>`）。
    pub extra_args: Vec<String>,
    /// 启用「按同度量簇整簇排除」。
    pub class_exclude: bool,
    /// 显式指定「不存在族唯一落点」的宿主族名（空 = 自己挑）。
    pub landing_face: String,
    /// 「按簇排除」结论的缓存目录。
    pub class_cache_dir: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct FcClassCacheDoc {
    #[serde(default)]
    version: i64,
    #[serde(default)]
    key: String,
    #[serde(default)]
    result: FcClassResult,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    stats: BTreeMap<String, i64>,
}

/// `readFcClassCache(dir, key)`：键或版本不符一律视为 miss。
#[must_use]
pub fn read_fc_class_cache(dir: &str, key: &str) -> Option<FcClassResult> {
    if dir.is_empty() {
        return None;
    }
    let b = std::fs::read(std::path::Path::new(dir).join(FC_CLASS_CACHE_FILE_NAME)).ok()?;
    let doc: FcClassCacheDoc = serde_json::from_slice(&b).ok()?;
    if doc.version != FC_CLASS_CACHE_VERSION || doc.key != key || doc.result.assigned.is_empty() {
        return None;
    }
    Some(doc.result)
}

/// `writeFcClassCache(dir, key, res)`：先写 `.tmp` 再 rename；失败静默。
pub fn write_fc_class_cache(dir: &str, key: &str, res: &FcClassResult) {
    if dir.is_empty() {
        return;
    }
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let doc = FcClassCacheDoc {
        version: FC_CLASS_CACHE_VERSION,
        key: key.to_string(),
        result: res.clone(),
        stats: BTreeMap::new(),
    };
    let Ok(b) = serde_json::to_vec(&doc) else {
        return;
    };
    let path = std::path::Path::new(dir).join(FC_CLASS_CACHE_FILE_NAME);
    let tmp = format!("{}.tmp", path.display());
    if std::fs::write(&tmp, &b).is_err() {
        return;
    }
    let _ = std::fs::rename(&tmp, &path);
}

/// `WriteFcShield(profileDir, osType, seed, probe, allFiles)`（无环境上下文）。
///
/// # Errors
/// 建目录 / 写配置失败，或生成的 XML 自校验失败。
pub fn write_fc_shield(
    profile_dir: &str,
    os_type: &str,
    seed: i64,
    probe: &[FcProbeFace],
    all_files: &[String],
) -> Result<Option<FcShield>, InjectError> {
    write_fc_shield_with_env(
        profile_dir,
        os_type,
        seed,
        probe,
        all_files,
        &FcEnvContext::default(),
    )
}

/// `WriteFcShieldWithEnv`：分配 → 环境内基线测量 → 分配后剔除 → 按簇排除 → 自校验 → 落盘。
///
/// `probe` 或 claims 为空、或一个都没配上时返回 `Ok(None)`（调用方据此不设 `FONTCONFIG_FILE`）。
///
/// # Errors
/// 清缓存 / 建目录 / 写配置失败，或生成的 XML 自校验失败（拒绝落盘）。
#[allow(clippy::too_many_lines)]
pub fn write_fc_shield_with_env(
    profile_dir: &str,
    os_type: &str,
    seed: i64,
    probe: &[FcProbeFace],
    all_files: &[String],
    env_ctx: &FcEnvContext,
) -> Result<Option<FcShield>, InjectError> {
    let claims = fc_claim_families(os_type);
    if claims.is_empty() || probe.is_empty() {
        return Ok(None);
    }
    let cache_dir = std::path::Path::new(profile_dir).join(FC_CACHE_DIR_NAME);
    let cache_dir_s = cache_dir.to_string_lossy().into_owned();
    // 每次生成都是新映射：无条件清空缓存目录。
    if let Err(e) = std::fs::remove_dir_all(&cache_dir)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(InjectError::io("清 fontconfig 缓存失败", cache_dir_s, e));
    }
    std::fs::create_dir_all(&cache_dir)
        .map_err(|e| InjectError::io("建 fontconfig 缓存目录失败", cache_dir_s.clone(), e))?;

    let mut shuffled = fc_shuffle(probe, seed);
    // 比例 CJK 面当回退锚点：钉成 Reserved（可存在、不可分配）。
    let anchor_faces: BTreeSet<String> = shuffled
        .iter()
        .filter(|f| fc_fallback_anchor_path(&f.file))
        .map(|f| f.family.clone())
        .collect();
    if !anchor_faces.is_empty() {
        shuffled = mark_reserved(&shuffled, &anchor_faces);
    }
    let (mut assigned, dropped) = fc_allocate(&shuffled, &claims);
    if assigned.is_empty() {
        return Ok(None);
    }

    let mut pruned: Vec<String> = Vec::new();
    let mut reassigned: Vec<String> = Vec::new();
    let mut reserved_clusters: Vec<String> = Vec::new();
    let mut landing_family = env_ctx.landing_face.clone();
    let mut absent_family = String::new();
    let mut converged = false;
    let mut floor_backed = false;
    let mut reserved_order: Vec<String> = Vec::new();
    let mut env_absent = String::new();
    let mut env_pruned = false;
    let mut conv_iter: i64 = 0;
    let mut reserved_faces: BTreeSet<String> = BTreeSet::new();

    if !env_ctx.kernel_path.is_empty() {
        const MAX_ITER: i64 = 4;
        let mut cur = assigned.clone();
        conv_iter = 0;
        while conv_iter < MAX_ITER {
            let names = fc_claim_env_names(&cur, &shuffled);
            let tmp_doc = fc_render_xml(
                &cache_dir_s,
                &cur,
                &fc_reject_paths(&mark_kept(&shuffled, &cur), all_files),
            );
            let tmp_path =
                std::path::Path::new(profile_dir).join(format!("{FC_SHIELD_FILE_NAME}.probe"));
            if std::fs::write(&tmp_path, tmp_doc.as_bytes()).is_err() {
                break;
            }
            let m = fc_measure_env(
                &env_ctx.kernel_path,
                &tmp_path.to_string_lossy(),
                &env_ctx.env,
                &env_ctx.extra_args,
                &names,
            );
            let _ = std::fs::remove_file(&tmp_path);
            if !m.present || m.absent.is_zero() {
                break;
            }
            env_pruned = true;
            env_absent = m.absent.key();
            let pr = fc_prune_by_env_absent(&cur, &shuffled, &m, FcEnvPruneOption { floor: 0 });
            let mut new_reserved = false;
            for rf in &pr.reserved {
                if !reserved_faces.contains(rf) {
                    reserved_faces.insert(rf.clone());
                    reserved_order.push(rf.clone());
                    new_reserved = true;
                }
            }
            shuffled = mark_reserved(&shuffled, &reserved_faces);
            let mut same = !new_reserved && pr.assigned.len() == cur.len();
            if same {
                for (i, c) in cur.iter().enumerate() {
                    if pr.assigned[i].claim != c.claim || pr.assigned[i].face != c.face {
                        same = false;
                        break;
                    }
                }
            }
            cur = pr.assigned;
            pruned = pr.pruned;
            reassigned = pr.reassigned;
            if pr.floor_backoff {
                floor_backed = true;
            }
            if new_reserved {
                conv_iter += 1;
                continue;
            }
            if same {
                conv_iter += 1;
                break;
            }
            conv_iter += 1;
        }
        assigned = cur;
    }

    if env_ctx.class_exclude {
        let key = fc_class_key(os_type, &claims, &shuffled);
        let cr = match read_fc_class_cache(&env_ctx.class_cache_dir, &key) {
            Some(c) => c,
            None => {
                let c = fc_converge_by_class(
                    profile_dir,
                    &cache_dir_s,
                    &claims,
                    &shuffled,
                    &assigned,
                    all_files,
                    4,
                    fc_match_resolve,
                );
                write_fc_class_cache(&env_ctx.class_cache_dir, &key, &c);
                c
            }
        };
        assigned = cr.assigned;
        pruned = cr.pruned;
        reassigned = cr.reassigned;
        shuffled = mark_reserved_class(&shuffled, &cr.reserved);
        reserved_order = cr.reserved;
        env_pruned = true;
        env_absent = cr.absent_family.clone();
        conv_iter = cr.iterations;
        reserved_clusters = cr.reserved_clusters;
        absent_family = cr.absent_family;
        landing_family = cr.landing;
        converged = cr.ok;
    }
    if assigned.is_empty() {
        return Ok(None);
    }
    // 落点簇里只有落点那一个字面需要留在栈里。
    let mut keep_files: Vec<String> = Vec::new();
    if !landing_family.is_empty() {
        for f in &shuffled {
            if f.family == landing_family {
                keep_files.push(f.file.clone());
                break;
            }
        }
    }
    let with_kept = mark_kept(&shuffled, &assigned);
    let rejects = if !landing_family.is_empty() || !reserved_order.is_empty() {
        fc_rejects_with_landing(&assigned, &keep_files, all_files)
    } else {
        fc_reject_paths(&with_kept, all_files)
    };
    let doc = fc_render_xml(&cache_dir_s, &assigned, &rejects);
    if let Err(e) = validate_fontconfig_xml(&doc) {
        return Err(InjectError::BadXml {
            name: FC_SHIELD_FILE_NAME,
            source: e,
        });
    }
    let conf_path = std::path::Path::new(profile_dir).join(FC_SHIELD_FILE_NAME);
    let conf_path_s = conf_path.to_string_lossy().into_owned();
    std::fs::write(&conf_path, doc.as_bytes())
        .map_err(|e| InjectError::io("写 whorl-fonts.conf 失败", conf_path_s.clone(), e))?;
    Ok(Some(FcShield {
        conf_path: conf_path_s,
        cache_dir: cache_dir_s,
        assigned,
        dropped,
        pool: probe.len() as i64,
        pruned,
        reassigned,
        env_absent,
        env_pruned,
        reserved: reserved_order,
        env_iterations: conv_iter,
        floor_backoff: floor_backed,
        reserved_clusters,
        absent_family,
        converged,
        landing: landing_family,
    }))
}
