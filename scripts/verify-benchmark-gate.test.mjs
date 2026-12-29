import test from 'node:test';
import assert from 'node:assert/strict';
import { computeBenchmarkScore, evaluateMeasureTextLinearity } from './verify-benchmark-gate.mjs';

test('measureText linearity: noise-off exact sample aligns with zero spread and frac256', () => {
  const r = evaluateMeasureTextLinearity({
    w16: 648.03515625 / 4.5,
    w72: 648.03515625,
    w720: 648.03515625 * 10,
  });
  assert.equal(r.valid, true);
  assert.equal(r.scaled16, 648.03515625);
  assert.equal(r.px72, 648.03515625);
  assert.equal(r.scaled720, 648.03515625);
  assert.equal(r.spread, 0);
  assert.equal(r.frac256, 0);
  assert.equal(r.linearAligned, true);
});

test('measureText linearity: fingerprint-noise drift sample exceeds thresholds', () => {
  const r = evaluateMeasureTextLinearity({
    w16: 646.825836 / 4.5,
    w72: 646.826416,
    w720: 646.8265625 * 10,
  });
  assert.equal(r.valid, true);
  assert.ok(r.spread > 1e-6, `expected spread > 1e-6, got ${r.spread}`);
  assert.ok(r.frac256 > 0.001, `expected frac256 > 0.001, got ${r.frac256}`);
  assert.ok(Math.abs(r.frac256 - 0.4375) < 1e-4, `expected frac256 ~ 0.4375, got ${r.frac256}`);
  assert.equal(r.linearAligned, false);
});

test('measureText linearity: missing or non-finite samples are invalid and never aligned', () => {
  const base = { w16: 648.03515625 / 4.5, w72: 648.03515625, w720: 648.03515625 * 10 };
  const invalidInputs = [
    undefined,
    null,
    {},
    { w16: base.w16, w72: base.w72 },
    { ...base, w16: NaN },
    { ...base, w72: NaN },
    { ...base, w720: NaN },
    { ...base, w16: Infinity },
    { ...base, w72: -Infinity },
    { ...base, w720: null },
    { ...base, w720: '648.03515625' },
  ];
  for (const input of invalidInputs) {
    const r = evaluateMeasureTextLinearity(input);
    assert.equal(r.valid, false, `expected invalid for ${JSON.stringify(input)}`);
    assert.equal(r.linearAligned, false);
  }
});

test('computeBenchmarkScore remains exported and scores 14 on distinct signals', () => {
  assert.equal(typeof computeBenchmarkScore, 'function');
  const sig = {
    canvas: ['c1', 'c2', 'c3'],
    webgl: ['g1', 'g2', 'g3'],
    audio: ['a1', 'a2', 'a3'],
    textMetrics: ['t1', 't2', 't3'],
    domRect: ['d1', 'd2', 'd3'],
    fonts: ['f1', 'f2', 'f3'],
    voices: ['v1', 'v2', 'v3'],
  };
  const stock = { canvas: 'cs', webgl: 'gs', audio: 'as', textMetrics: 'ts', domRect: 'ds', fonts: 'fs', voices: 'vs' };
  const r = computeBenchmarkScore(sig, stock, true);
  assert.equal(r.score, 14);
  assert.ok(Object.values(r.classes).every((c) => c === 'different'));
});
