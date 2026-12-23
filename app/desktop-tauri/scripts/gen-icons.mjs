#!/usr/bin/env node
/**
 * Generate the Whorl desktop icon set (pure Node, zero dependencies).
 * Output: 32x32.png, 128x128.png, 128x128@2x.png, icon.png, icon.ico, icon.icns
 * in ../src-tauri/icons. The swirl mark is drawn analytically with 2x supersampling.
 */
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const OUT_DIR = path.resolve(__dirname, '..', 'src-tauri', 'icons');

// ---------------------------------------------------------------- PNG ----
const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n += 1) {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i += 1) c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const body = Buffer.concat([Buffer.from(type, 'ascii'), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body), 0);
  return Buffer.concat([len, body, crc]);
}

function encodePng(width, height, rgba) {
  const stride = width * 4;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y += 1) {
    raw[y * (stride + 1)] = 0;
    rgba.copy(raw, y * (stride + 1) + 1, y * stride, (y + 1) * stride);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', zlib.deflateSync(raw, { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

// -------------------------------------------------------------- drawing ---
function smoothstep(edge0, edge1, x) {
  const t = Math.max(0, Math.min(1, (x - edge0) / (edge1 - edge0)));
  return t * t * (3 - 2 * t);
}

function mix(a, b, t) {
  return a + (b - a) * t;
}

function sample(x, y) {
  // x, y in [-1, 1] relative to icon center.
  const r = Math.hypot(x, y);
  const rr = r / 0.86;
  if (rr > 1) return [0, 0, 0, 0];
  // Rounded-square mask.
  const half = 0.86;
  const rad = 0.26;
  const qx = Math.max(Math.abs(x) - (half - rad), 0);
  const qy = Math.max(Math.abs(y) - (half - rad), 0);
  const box = Math.hypot(qx, qy) - rad;
  const bgAlpha = 1 - smoothstep(-0.02, 0.02, box);
  if (bgAlpha <= 0) return [0, 0, 0, 0];

  let cr = 16;
  let cg = 20;
  let cb = 24;

  const theta = Math.atan2(y, x);
  const rn = r / 0.74;
  // Three-arm spiral: the band center sits at rn = (theta + k*2pi)/ (6pi) style.
  if (rn > 0.14 && rn < 1.0) {
    const arms = 3;
    const phase = arms * theta - 7.5 * rn;
    const band = Math.sin(phase);
    const width = 0.55 * (1 - 0.35 * rn);
    const armAlpha = smoothstep(width - 0.22, width + 0.06, band)
      * smoothstep(0.14, 0.2, rn)
      * (1 - smoothstep(0.86, 1.0, rn));
    if (armAlpha > 0) {
      const t = Math.max(0, Math.min(1, 0.5 + theta / (2 * Math.PI) + 0.25 * rn));
      const sr = mix(34, 139, t);
      const sg = mix(211, 92, t);
      const sb = mix(238, 246, t);
      cr = mix(cr, sr, armAlpha);
      cg = mix(cg, sg, armAlpha);
      cb = mix(cb, sb, armAlpha);
    }
  }
  // Center hub.
  const hub = 1 - smoothstep(0.09, 0.13, r);
  if (hub > 0) {
    cr = mix(cr, 226, hub);
    cg = mix(cg, 232, hub);
    cb = mix(cb, 240, hub);
  }
  return [Math.round(cr), Math.round(cg), Math.round(cb), Math.round(bgAlpha * 255)];
}

function render(size) {
  const buf = Buffer.alloc(size * size * 4);
  const ss = size <= 256 ? 2 : 1;
  for (let py = 0; py < size; py += 1) {
    for (let px = 0; px < size; px += 1) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      for (let sy = 0; sy < ss; sy += 1) {
        for (let sx = 0; sx < ss; sx += 1) {
          const x = ((px + (sx + 0.5) / ss) / size) * 2 - 1;
          const y = ((py + (sy + 0.5) / ss) / size) * 2 - 1;
          const [sr, sg, sb, sa] = sample(x, y);
          r += sr * sa;
          g += sg * sa;
          b += sb * sa;
          a += sa;
        }
      }
      const n = ss * ss;
      const alpha = a / n;
      const off = (py * size + px) * 4;
      if (alpha > 0) {
        buf[off] = Math.round(r / a);
        buf[off + 1] = Math.round(g / a);
        buf[off + 2] = Math.round(b / a);
        buf[off + 3] = Math.round(alpha);
      }
    }
  }
  return buf;
}

// -------------------------------------------------------------- ICO -------
function icoEntryBmp(rgba, size) {
  const header = Buffer.alloc(40);
  header.writeUInt32LE(40, 0);
  header.writeInt32LE(size, 4);
  header.writeInt32LE(size * 2, 8);
  header.writeUInt16LE(1, 12);
  header.writeUInt16LE(32, 14);
  header.writeUInt32LE(0, 16);
  const xor = Buffer.alloc(size * size * 4);
  for (let y = 0; y < size; y += 1) {
    const srcRow = (size - 1 - y) * size * 4;
    for (let x = 0; x < size; x += 1) {
      const s = srcRow + x * 4;
      const d = (y * size + x) * 4;
      xor[d] = rgba[s + 2];
      xor[d + 1] = rgba[s + 1];
      xor[d + 2] = rgba[s];
      xor[d + 3] = rgba[s + 3];
    }
  }
  const maskStride = Math.ceil(size / 32) * 4;
  const and = Buffer.alloc(maskStride * size);
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      const alpha = rgba[((size - 1 - y) * size + x) * 4 + 3];
      if (alpha < 128) and[y * maskStride + (x >> 3)] |= 1 << (7 - (x & 7));
    }
  }
  return Buffer.concat([header, xor, and]);
}

function encodeIco(images) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(images.length, 4);
  const dir = Buffer.alloc(16 * images.length);
  let offset = 6 + dir.length;
  images.forEach((img, i) => {
    const e = i * 16;
    dir[e] = img.size >= 256 ? 0 : img.size;
    dir[e + 1] = img.size >= 256 ? 0 : img.size;
    dir[e + 2] = 0;
    dir[e + 3] = 0;
    dir.writeUInt16LE(1, e + 4);
    dir.writeUInt16LE(32, e + 6);
    dir.writeUInt32LE(img.data.length, e + 8);
    dir.writeUInt32LE(offset, e + 12);
    offset += img.data.length;
  });
  return Buffer.concat([header, dir, ...images.map((i) => i.data)]);
}

// -------------------------------------------------------------- ICNS ------
function encodeIcns(entries) {
  const parts = [Buffer.from('icns', 'ascii'), Buffer.alloc(4)];
  let total = 8;
  for (const e of entries) {
    const head = Buffer.alloc(8);
    head.write(e.type, 0, 4, 'ascii');
    head.writeUInt32BE(e.data.length + 8, 4);
    parts.push(head, e.data);
    total += e.data.length + 8;
  }
  parts[1].writeUInt32BE(total, 0);
  return Buffer.concat(parts);
}

// -------------------------------------------------------------- main ------
fs.mkdirSync(OUT_DIR, { recursive: true });
const png32 = encodePng(32, 32, render(32));
const png128 = encodePng(128, 128, render(128));
const png256 = encodePng(256, 256, render(256));

fs.writeFileSync(path.join(OUT_DIR, '32x32.png'), png32);
fs.writeFileSync(path.join(OUT_DIR, '128x128.png'), png128);
fs.writeFileSync(path.join(OUT_DIR, '128x128@2x.png'), png256);
fs.writeFileSync(path.join(OUT_DIR, 'icon.png'), png256);

const ico = encodeIco([
  { size: 16, data: icoEntryBmp(render(16), 16) },
  { size: 32, data: icoEntryBmp(render(32), 32) },
  { size: 48, data: icoEntryBmp(render(48), 48) },
  { size: 256, data: png256 },
]);
fs.writeFileSync(path.join(OUT_DIR, 'icon.ico'), ico);

const icns = encodeIcns([
  { type: 'ic07', data: png128 },
  { type: 'ic08', data: png256 },
]);
fs.writeFileSync(path.join(OUT_DIR, 'icon.icns'), icns);

const names = ['32x32.png', '128x128.png', '128x128@2x.png', 'icon.png', 'icon.ico', 'icon.icns'];
let total = 0;
for (const n of names) {
  const size = fs.statSync(path.join(OUT_DIR, n)).size;
  total += size;
  console.log(`${n}: ${size} bytes`);
}
console.log(`total: ${total} bytes`);
