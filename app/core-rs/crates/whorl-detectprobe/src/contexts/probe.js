import {snapshot} from './snapshot.js';

const localeFields = ['locale', 'timeZone'];
const navigatorFields = ['userAgent', 'platform', 'language', 'languages', 'hardwareConcurrency'];
const webglFields = ['webgl1', 'webgl2'];
const fields = [...localeFields, ...navigatorFields];
const windowFields = [...fields, ...webglFields];
const workerUrl = new URL('./worker.js', import.meta.url);
const workletUrl = new URL('./worklet.js', import.meta.url);
const frameUrl = new URL('./frame', import.meta.url);
const timeoutMs = 4500;

function request(receiver, token, send) {
  return new Promise((resolve, reject) => {
    function done(result, error) {
      clearTimeout(timer);
      receiver.removeEventListener('message', onMessage);
      receiver.removeEventListener('error', onError);
      if (error) reject(error);
      else resolve(result);
    }

    function onMessage(event) {
      if (event.data?.token !== token) return;
      done(event.data.values, event.data.error);
    }

    function onError(event) {
      done(undefined, event.message || 'context error');
    }

    const timer = setTimeout(() => done(undefined, 'message timeout'), timeoutMs);
    receiver.addEventListener('message', onMessage);
    receiver.addEventListener('error', onError);
    receiver.start?.();
    try {
      send();
    } catch (error) {
      done(undefined, error);
    }
  });
}

async function dedicatedWorker(token) {
  const worker = new Worker(workerUrl, {type: 'module'});
  try {
    return await request(worker, token, () => worker.postMessage(token));
  } finally {
    worker.terminate();
  }
}

async function sharedWorker(token) {
  const worker = new SharedWorker(workerUrl, {type: 'module', name: token});
  try {
    return await request(worker.port, token, () => worker.port.postMessage(token));
  } finally {
    worker.port.close();
  }
}

async function serviceWorker(token) {
  const registration = await navigator.serviceWorker.register(workerUrl, {type: 'module'});
  try {
    const end = performance.now() + timeoutMs;
    while (registration.active?.state !== 'activated') {
      if (performance.now() >= end) throw new Error('activation timeout');
      await new Promise(resolve => setTimeout(resolve, 30));
    }
    const {port1, port2} = new MessageChannel();
    try {
      return await request(port1, token, () => registration.active.postMessage(token, [port2]));
    } finally {
      port1.close();
    }
  } finally {
    await registration.unregister();
  }
}

async function audioWorklet(token) {
  const audio = new OfflineAudioContext(1, 128, 44100);
  await audio.audioWorklet.addModule(workletUrl);
  const worklet = new AudioWorkletNode(audio, 'whorl-context-probe', {
    processorOptions: {token},
  });
  try {
    worklet.connect(audio.destination);
    const [values] = await Promise.all([
      request(worklet.port, token, () => {}),
      audio.startRendering(),
    ]);
    return values;
  } finally {
    worklet.disconnect();
    worklet.port.close();
  }
}

async function frame(kind) {
  const element = document.createElement('iframe');
  element.hidden = true;
  try {
    if (kind === 'aboutBlank') {
      document.body.append(element);
    } else {
      if (kind === 'srcdoc') element.srcdoc = '<!doctype html><title>Whorl context fixture</title>';
      else element.src = frameUrl;
      await new Promise(resolve => {
        element.onload = resolve;
        document.body.append(element);
      });
    }
    const expected = {aboutBlank: 'about:blank', srcdoc: 'about:srcdoc', http: frameUrl.href};
    if (element.contentWindow.location.href !== expected[kind]) throw new Error('unexpected frame URL');
    return snapshot(element.contentWindow);
  } finally {
    element.remove();
  }
}

function collect(task) {
  let timer;
  return Promise.race([
    Promise.resolve().then(task).then(values => ({values}), error => ({error: String(error)})),
    new Promise(resolve => {
      timer = setTimeout(() => resolve({error: 'context timeout'}), 2 * timeoutMs);
    }),
  ]).finally(() => clearTimeout(timer));
}

const contextFields = {
  main: windowFields,
  dedicatedWorker: fields,
  sharedWorker: fields,
  serviceWorker: fields,
  audioWorklet: localeFields,
  iframeAboutBlank: windowFields,
  iframeSrcdoc: windowFields,
  iframeHttp: windowFields,
};

function valid(field, value) {
  if (field === 'webgl1' || field === 'webgl2') {
    return value === null || (
      typeof value === 'object' &&
      typeof value.vendor === 'string' && value.vendor.length > 0 &&
      typeof value.renderer === 'string' && value.renderer.length > 0 &&
      Number.isInteger(value.maxTextureSize) && value.maxTextureSize > 0
    );
  }
  if (field === 'hardwareConcurrency') return Number.isInteger(value) && value > 0;
  if (field === 'languages') return Array.isArray(value) && value.length > 0 &&
    value.every(language => typeof language === 'string' && language.length > 0);
  return typeof value === 'string' && value.length > 0;
}

function compare(contexts) {
  const issues = [];
  const main = contexts.main?.values;
  for (const [name, keys] of Object.entries(contextFields)) {
    const record = contexts[name];
    if (!record?.values) {
      issues.push({context: name, error: record?.error || 'missing context'});
      continue;
    }
    for (const key of keys) {
      if (!valid(key, record.values[key])) {
        issues.push({context: name, field: key, error: 'missing or invalid value'});
      } else if (name !== 'main' && valid(key, main?.[key]) &&
          JSON.stringify(record.values[key]) !== JSON.stringify(main[key])) {
        issues.push({context: name, field: key, error: 'value differs from main'});
      }
    }
  }
  return issues;
}

async function crossContext() {
  const token = crypto.randomUUID();
  const tasks = {
    main: () => snapshot(window),
    dedicatedWorker: () => dedicatedWorker(token),
    sharedWorker: () => sharedWorker(token),
    serviceWorker: () => serviceWorker(token),
    audioWorklet: () => audioWorklet(token),
    iframeAboutBlank: () => frame('aboutBlank'),
    iframeSrcdoc: () => frame('srcdoc'),
    iframeHttp: () => frame('http'),
  };
  const contexts = Object.fromEntries(await Promise.all(Object.entries(tasks).map(
    async ([name, task]) => [name, await collect(task)],
  )));
  const issues = compare(contexts);
  const withoutContext = {...contexts};
  delete withoutContext.serviceWorker;
  const missingContextDetected = compare(withoutContext).some(issue =>
    issue.context === 'serviceWorker' && issue.error === 'missing context');
  const mismatchedObservation = {
    ...contexts,
    dedicatedWorker: {
      values: {...contexts.dedicatedWorker.values, language: `${contexts.main.values?.language}-control`},
    },
  };
  const mismatchDetected = compare(mismatchedObservation).some(issue =>
    issue.context === 'dedicatedWorker' && issue.field === 'language' && issue.error === 'value differs from main');
  return {
    passed: issues.length === 0 && missingContextDetected && mismatchDetected,
    checkedContexts: Object.keys(contexts).filter(name => contexts[name].values),
    disagreements: issues.length,
    issues,
    negativeControl: {missingContextDetected, mismatchDetected},
  };
}

async function canvasPng(gradient) {
  const canvas = document.createElement('canvas');
  const width = gradient ? 32 : 2;
  canvas.width = width;
  canvas.height = 2;
  const context = canvas.getContext('2d');
  if (gradient) {
    const ramp = context.createLinearGradient(0, 0, width, 0);
    ramp.addColorStop(0, '#000');
    ramp.addColorStop(1, '#fff');
    context.fillStyle = ramp;
  } else {
    context.fillStyle = '#123456';
  }
  context.fillRect(0, 0, width, 2);
  const pixels = context.getImageData(0, 0, width, 2).data;
  const blob = await new Promise(resolve => canvas.toBlob(resolve));
  if (blob?.type !== 'image/png') throw new Error('canvas returned no PNG');
  const image = await createImageBitmap(blob);
  try {
    context.clearRect(0, 0, width, 2);
    context.drawImage(image, 0, 0);
    const decoded = context.getImageData(0, 0, width, 2).data;
    const expected = [18, 52, 86, 255];
    const mismatch = pixels.findIndex((value, i) => {
      if (value !== decoded[i]) return true;
      if (!gradient || i % 4 === 3) return value !== expected[i % 4];
      // Sample pixel centers and allow one level of quantization/dithering.
      const x = Math.floor(i / 4) % width;
      return Math.abs(value - (x + 0.5) * 255 / width) > 1;
    });
    return {
      pass: mismatch === -1,
      detail: mismatch === -1 ? '绘制 / 读回 / PNG 解码一致' : `RGBA[${mismatch}] 读回 ${pixels[mismatch]}，解码 ${decoded[mismatch]}`,
    };
  } finally {
    image.close();
  }
}

function webglReadback(kind = 'webgl') {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 2;
  const gl = canvas.getContext(kind);
  if (!gl) return {skipped: true, detail: `${kind} 上下文不可用`};
  gl.clearColor(1, 0, 1, 1);
  gl.clear(gl.COLOR_BUFFER_BIT);
  const pixels = new Uint8Array(16);
  gl.readPixels(0, 0, 2, 2, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
  const error = gl.getError();
  const expected = [255, 0, 255, 255];
  const pass = error === gl.NO_ERROR && pixels.every((value, i) => value === expected[i % 4]);
  const lose = gl.getExtension('WEBGL_lose_context');
  if (lose) lose.loseContext();
  return {pass, detail: pass ? `${kind} 纯色读回一致` : `glError=${error}, RGBA=${pixels}`};
}

async function silentAudio() {
  const audio = new OfflineAudioContext(1, 128, 44100);
  const source = audio.createBufferSource();
  source.buffer = audio.createBuffer(1, 128, 44100);
  source.connect(audio.destination);
  source.start();
  const rendered = await audio.startRendering();
  const samples = rendered.getChannelData(0);
  return {pass: samples.length === 128 && samples.every(sample => sample === 0), detail: '128 帧静音输出为零'};
}

async function behavior() {
  const tasks = {
    canvasRoundTrip: () => canvasPng(false),
    canvasGradient: () => canvasPng(true),
    webglReadback: () => webglReadback('webgl'),
    webgl2Readback: () => webglReadback('webgl2'),
    silentAudio,
  };
  const entries = await Promise.all(Object.entries(tasks).map(
    async ([name, task]) => {
      const {values, error} = await collect(task);
      return [name, values || {pass: false, detail: error}];
    },
  ));
  const passed = entries.every(([name, result]) =>
    result.pass === true || ((name === 'webglReadback' || name === 'webgl2Readback') && result.skipped === true));
  return {passed, cases: Object.fromEntries(entries)};
}

export async function run() {
  const [contexts, contracts] = await Promise.all([crossContext(), behavior()]);
  return {crossContext: contexts, behaviorContracts: contracts};
}
