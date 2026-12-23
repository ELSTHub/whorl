//! `normalizeScreen`：把可能残缺的屏幕数据补成自洽的一组（Go `fpgen.go`）。

/// 屏幕字段缺失时的兜底（与 inject.BuildConfig 历史上用的 1920x1080 一致）。
pub(crate) const FALLBACK_SCREEN_WIDTH: i64 = 1920;
pub(crate) const FALLBACK_SCREEN_HEIGHT: i64 = 1080;

/// 规则：宽高缺失 → 兜底档；可用区缺失或越界 → 从屏幕高度扣掉 40px 任务栏。
#[must_use]
pub(crate) fn normalize_screen(
    mut sw: i64,
    mut sh: i64,
    mut aw: i64,
    mut ah: i64,
    mut dpr: f64,
) -> (i64, i64, i64, i64, f64) {
    if sw <= 0 || sh <= 0 {
        sw = FALLBACK_SCREEN_WIDTH;
        sh = FALLBACK_SCREEN_HEIGHT;
    }
    if dpr <= 0.0 {
        dpr = 1.0;
    }
    if aw <= 0 || aw > sw {
        aw = sw;
    }
    if ah <= 0 || ah >= sh {
        ah = sh - 40;
        if ah <= 0 {
            ah = sh;
        }
    }
    (sw, sh, aw, ah, dpr)
}
