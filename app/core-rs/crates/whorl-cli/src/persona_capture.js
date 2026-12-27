(async () => {
  const canvas = document.createElement('canvas');
  const canvas2d = canvas.getContext('2d');
  const sampleFonts = [
    'Arial', 'Calibri', 'Consolas', 'DejaVu Sans', 'Helvetica Neue',
    'Liberation Sans', 'Microsoft YaHei', 'Noto Sans', 'PingFang SC',
    'Segoe UI', 'Songti SC', 'Times New Roman',
  ];
  const fontSamples = canvas2d ? sampleFonts.filter((font) => {
    const text = 'Whorl MWi123';
    return ['serif', 'monospace', 'sans-serif'].some((fallback) => {
      canvas2d.font = `32px ${fallback}`;
      const baseline = canvas2d.measureText(text).width;
      canvas2d.font = `32px "${font}", ${fallback}`;
      return canvas2d.measureText(text).width !== baseline;
    });
  }) : [];

  let webglRenderer = null;
  try {
    const glCanvas = document.createElement('canvas');
    const gl = glCanvas.getContext('webgl2') || glCanvas.getContext('webgl');
    if (gl) {
      const info = gl.getExtension('WEBGL_debug_renderer_info');
      webglRenderer = gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER);
      gl.getExtension('WEBGL_lose_context')?.loseContext();
    }
  } catch {
    // A browser or system policy may disable WebGL.
  }

  let audioBaseLatencySeconds = null;
  try {
    const audio = new AudioContext();
    audioBaseLatencySeconds = Number.isFinite(audio.baseLatency) ? audio.baseLatency : null;
    await audio.close();
  } catch {
    // A missing or disabled audio device has no observed latency.
  }

  const waitBriefly = (promise, fallback) => new Promise((resolve) => {
    const timer = setTimeout(() => resolve(fallback), 1500);
    promise.then(resolve, () => resolve(fallback)).finally(() => clearTimeout(timer));
  });
  const observeMediaDevices = async () => {
    const devices = await navigator.mediaDevices?.enumerateDevices();
    if (!devices) return null;
    return {
      audioInput: devices.filter(({ kind }) => kind === 'audioinput').length,
      audioOutput: devices.filter(({ kind }) => kind === 'audiooutput').length,
      videoInput: devices.filter(({ kind }) => kind === 'videoinput').length,
    };
  };
  const observeGeolocationPermission = async () => {
    const status = await navigator.permissions?.query({ name: 'geolocation' });
    return status?.state ?? null;
  };
  const [adapter, voices, mediaDevices, geolocationPermission] = await Promise.all([
    navigator.gpu ? waitBriefly(navigator.gpu.requestAdapter(), null) : null,
    globalThis.speechSynthesis ? waitBriefly(new Promise((resolve) => {
      const voices = speechSynthesis.getVoices();
      if (voices.length) resolve(voices);
      else speechSynthesis.addEventListener('voiceschanged', () => resolve(speechSynthesis.getVoices()), { once: true });
    }), []) : [],
    waitBriefly(observeMediaDevices(), null),
    waitBriefly(observeGeolocationPermission(), null),
  ]);

  return {
    hardwareConcurrency: navigator.hardwareConcurrency,
    deviceMemoryGib: navigator.deviceMemory ?? null,
    screen: { width: screen.width, height: screen.height, devicePixelRatio },
    webglRenderer,
    webgpuFeatures: adapter ? [...adapter.features].sort() : null,
    mediaDevices,
    geolocationPermission,
    fontSamples,
    audioBaseLatencySeconds,
    voiceLanguages: [...new Set(voices.map((voice) => voice.lang))].sort(),
  };
})()
