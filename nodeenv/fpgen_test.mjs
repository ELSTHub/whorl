import { ensureModel, generate, trace } from 'fpgen-js';
await ensureModel();
console.log('MODEL OK');
const fp = generate({ browser: 'Chrome', os: 'Windows' });
console.log(JSON.stringify(fp, null, 1).slice(0, 1800));
