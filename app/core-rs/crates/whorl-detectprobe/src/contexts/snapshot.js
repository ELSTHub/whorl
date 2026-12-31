export function localeSnapshot(realm) {
  const {locale, timeZone} = new realm.Intl.DateTimeFormat().resolvedOptions();
  return {locale, timeZone};
}

export function webglSnapshot(realm, kind) {
  try {
    const canvas = realm.document?.createElement?.('canvas');
    if (!canvas) return null;
    const gl = canvas.getContext(kind);
    if (!gl) return null;
    const ext = gl.getExtension('WEBGL_debug_renderer_info');
    const vendor = ext ? gl.getParameter(ext.UNMASKED_VENDOR_WEBGL) : gl.getParameter(gl.VENDOR);
    const renderer = ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER);
    const info = {
      vendor: String(vendor),
      renderer: String(renderer),
      maxTextureSize: gl.getParameter(gl.MAX_TEXTURE_SIZE),
      maxRenderbufferSize: gl.getParameter(gl.MAX_RENDERBUFFER_SIZE),
      version: String(gl.getParameter(gl.VERSION)),
      shadingLanguageVersion: String(gl.getParameter(gl.SHADING_LANGUAGE_VERSION)),
    };
    const lose = gl.getExtension('WEBGL_lose_context');
    if (lose) lose.loseContext();
    return info;
  } catch {
    return null;
  }
}

export function snapshot(realm) {
  const nav = realm.navigator;
  const base = {
    ...localeSnapshot(realm),
    userAgent: nav.userAgent,
    platform: nav.platform,
    language: nav.language,
    languages: Array.from(nav.languages),
    hardwareConcurrency: nav.hardwareConcurrency,
  };
  if (realm.document) {
    base.webgl1 = webglSnapshot(realm, 'webgl');
    base.webgl2 = webglSnapshot(realm, 'webgl2');
  }
  return base;
}
