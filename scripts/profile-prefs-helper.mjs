#!/usr/bin/env node
// Node-only fixture editor / inspector for scripts/verify-profile-cycles.ps1.
// Operates exclusively on the --profile passed by the caller.
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert";
import { isDeepStrictEqual } from "node:util";

const OTHER_ID = "other-ext-id";
const OTHER_PATH = String.raw`C:\somewhere\other-ext`;
const OTHER_NAME = "OtherExt";
const OTHER_MAC = "other-mac";
const OTHER_ENC = "other-encrypted-mac";
const WHORL_INJECT_NAME = "WhorlInject";
const WHORL_INJECT_MAC = "whorl-synthetic-mac";
const WHORL_INJECT_ENC = "whorl-synthetic-encrypted-mac";
const SUPER_MAC = "synthetic-super-mac";
const SUPER_ENC = "synthetic-super-encrypted-hash";
const KEEP = "whorlTestKeep";
const KEEP_VALUE = { n: 1 };

function parseArgs(argv) {
  const [cmd, ...rest] = argv;
  const opts = {};
  for (let i = 0; i < rest.length; i += 2) {
    const k = rest[i];
    if (!k.startsWith("--") || i + 1 >= rest.length) throw new Error(`bad argument: ${k}`);
    opts[k.slice(2)] = rest[i + 1];
  }
  return { cmd, opts };
}

function isObj(v) { return v !== null && typeof v === "object" && !Array.isArray(v); }
function hasOwn(v, k) { return isObj(v) && Object.prototype.hasOwnProperty.call(v, k); }
function normPath(p) { return String(p).replace(/\\/g, "/").replace(/\/+$/, ""); }
function readDoc(file) {
  if (!fs.existsSync(file)) return { exists: false, doc: null, error: null, size: 0 };
  try {
    const buf = fs.readFileSync(file);
    return { exists: true, doc: JSON.parse(buf.toString("utf8")), error: null, size: buf.length };
  } catch (e) {
    return { exists: true, doc: null, error: String(e && e.message || e), size: fs.statSync(file).size };
  }
}
function writeDoc(file, doc) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify(doc));
}

function inspectFile(profile, rel, whorlId) {
  const file = path.join(profile, "Default", rel);
  const { exists, doc, error, size } = readDoc(file);
  const out = { file, exists, size, parsed: error === null && isObj(doc), error };
  if (!out.parsed) return out;
  const ext = isObj(doc.extensions) ? doc.extensions : {};
  const settings = isObj(ext.settings) ? ext.settings : {};
  const target = normPath(path.join(profile, "whorl-inject-ext")).toLowerCase();
  const entries = Object.entries(settings).map(([id, e]) => {
    const p = isObj(e) && typeof e.path === "string" ? e.path : null;
    const n = p === null ? null : normPath(p).toLowerCase();
    return {
      id, path: p, manifestName: isObj(e) && isObj(e.manifest) && typeof e.manifest.name === "string" ? e.manifest.name : null,
      isOurs: n === target || (n !== null && path.posix.basename(n) === "whorl-inject-ext") || (isObj(e) && isObj(e.manifest) && e.manifest.name === WHORL_INJECT_NAME),
      isSyntheticWhorl: id === whorlId || (isObj(e) && isObj(e.manifest) && e.manifest.name === WHORL_INJECT_NAME),
      isOther: id === OTHER_ID || p === OTHER_PATH,
    };
  });
  const prot = isObj(doc.protection) ? doc.protection : {};
  const macs = isObj(prot.macs) ? prot.macs : {};
  const mext = isObj(macs.extensions) ? macs.extensions : {};
  out.topLevelKeys = Object.keys(doc);
  out.rawDocument = doc;
  out.settings = entries;
  out.rawSettings = settings;
  out.oursSettingIds = entries.filter(e => e.isOurs).map(e => e.id);
  out.syntheticWhorlSetting = hasOwn(settings, whorlId);
  out.other = {
    settingPresent: hasOwn(settings, OTHER_ID),
    rawSetting: settings[OTHER_ID],
    macPresent: hasOwn(mext.settings, OTHER_ID), mac: isObj(mext.settings) ? mext.settings[OTHER_ID] : null,
    encPresent: hasOwn(mext.settings_encrypted_hash, OTHER_ID), enc: isObj(mext.settings_encrypted_hash) ? mext.settings_encrypted_hash[OTHER_ID] : null,
  };
  out.keepTest = { present: hasOwn(doc, KEEP), value: doc[KEEP] };
  out.protectionKeys = Object.keys(prot);
  out.macsKeys = Object.keys(macs);
  out.macSettings = isObj(mext.settings) ? mext.settings : {};
  out.macEncrypted = isObj(mext.settings_encrypted_hash) ? mext.settings_encrypted_hash : {};
  out.superMacPresent = hasOwn(prot, "super_mac");
  out.superMac = prot.super_mac ?? null;
  out.superEncryptedHashPresent = hasOwn(prot, "super_encrypted_hash");
  out.superEncryptedHash = prot.super_encrypted_hash ?? null;
  return out;
}

function inspectProfile(profile, whorlId) {
  const files = {};
  for (const rel of ["Preferences", "Secure Preferences"]) files[rel] = inspectFile(profile, rel, whorlId);
  return { profile, whorlId, inspectedAt: new Date().toISOString(), files };
}
function snapshotDoc(profile, whorlId) {
  const snap = inspectProfile(profile, whorlId);
  for (const [rel, f] of Object.entries(snap.files)) {
    if (f.parsed) f.rawDocument = JSON.parse(fs.readFileSync(path.join(profile, "Default", rel), "utf8"));
  }
  return snap;
}
function stripRawForOutput(obj) {
  if (!obj || typeof obj !== "object") return;
  if (obj.files) {
    for (const f of Object.values(obj.files)) { if (f && typeof f === "object") delete f.rawDocument; }
  }
}

function inject(profile, whorlId, mode = "whorl") {
  const prefFile = path.join(profile, "Default", "Preferences");
  const secFile = path.join(profile, "Default", "Secure Preferences");
  const pref = readDoc(prefFile);
  const sec = readDoc(secFile);
  if (!pref.exists || pref.error || !isObj(pref.doc)) throw new Error(`Preferences missing or invalid: ${pref.error || "not an object"}`);
  if (!sec.exists || sec.error || !isObj(sec.doc)) throw new Error(`Secure Preferences missing or invalid: ${sec.error || "not an object"}`);
  const p = pref.doc, s = sec.doc;
  p.extensions ??= {}; p.extensions.settings ??= {};
  p.extensions.settings[OTHER_ID] = { path: OTHER_PATH, manifest: { name: OTHER_NAME, version: "9.9", manifest_version: 3 }, location: 4, state: 1 };
  p[KEEP] = structuredClone(KEEP_VALUE);
  s.extensions ??= {}; s.extensions.settings ??= {};
  s.extensions.settings[OTHER_ID] = { path: OTHER_PATH, manifest: { name: OTHER_NAME, version: "9.9", manifest_version: 3 }, location: 4, state: 1 };
  if (mode === "whorl") s.extensions.settings[whorlId] = { path: path.join(profile, "whorl-inject-ext"), manifest: { name: WHORL_INJECT_NAME, version: "1.0", manifest_version: 3 }, location: 4, state: 1 };
  s.protection ??= {};
  s.protection.macs ??= {}; s.protection.macs.extensions ??= {};
  s.protection.macs.extensions.settings ??= {};
  s.protection.macs.extensions.settings_encrypted_hash ??= {};
  s.protection.macs.extensions.settings[OTHER_ID] = OTHER_MAC;
  s.protection.macs.extensions.settings_encrypted_hash[OTHER_ID] = OTHER_ENC;
  if (mode === "whorl") s.protection.macs.extensions.settings[whorlId] = WHORL_INJECT_MAC;
  if (mode === "whorl") s.protection.macs.extensions.settings_encrypted_hash[whorlId] = WHORL_INJECT_ENC;
  s.protection.super_mac = SUPER_MAC;
  s.protection.super_encrypted_hash = SUPER_ENC;
  writeDoc(prefFile, p);
  writeDoc(secFile, s);
  return { injectedAt: new Date().toISOString(), mode, whorlId, files: [prefFile, secFile],
    injected: { keep: structuredClone(KEEP_VALUE), other: { id: OTHER_ID, path: OTHER_PATH, name: OTHER_NAME, mac: OTHER_MAC, encryptedMac: OTHER_ENC }, whorlId, superMac: SUPER_MAC, superEncryptedHash: SUPER_ENC } };
}

function verifyClean(profile, whorlId, beforePath) {
  const checks = [];
  const add = (name, ok, detail) => checks.push({ name, ok: !!ok, detail });
  const beforeRaw = JSON.parse(fs.readFileSync(beforePath, "utf8"));
  const before = beforeRaw.files ? beforeRaw : snapshotDoc(profile, whorlId);
  const after = snapshotDoc(profile, whorlId);
  const removedSettingIds = new Set([whorlId]);
  for (const rel of ["Preferences", "Secure Preferences"]) {
    const b = before.files[rel], a = after.files[rel];
    const tag = rel === "Preferences" ? "Preferences" : "SecurePreferences";
    if (b.oursSettingIds) for (const id of b.oursSettingIds) removedSettingIds.add(id);
    if (b.exists && b.parsed && !a.exists) {
      add(`${tag}.file-still-present`, false, `${a.file} was deleted`);
      continue;
    }
    if (!a.exists) { add(`${tag}.json-parsable`, true, "file absent (nothing to scrub)"); continue; }
    add(`${tag}.json-parsable`, a.parsed, a.error || `size=${a.size}`);
    if (!a.parsed) continue;
    const oursAfter = a.settings.filter(e => e.isOurs || removedSettingIds.has(e.id));
    add(`${tag}.no-WhorlInject-settings`, oursAfter.length === 0,
      oursAfter.length ? JSON.stringify(oursAfter.map(e => ({ id: e.id, path: e.path, name: e.manifestName }))) : "no path ending whorl-inject-ext, manifest.name WhorlInject, or removed id");
    if (b.exists && b.parsed) {
      const otherB = b.other, otherA = a.other;
      const shouldCheckOther = otherB.settingPresent || otherB.macPresent || otherB.encPresent;
      if (shouldCheckOther) {
        add(`${tag}.third-party-setting-preserved`, otherA.settingPresent && isDeepStrictEqual(otherA.rawSetting, otherB.rawSetting),
          JSON.stringify({ before: otherB.settingPresent, after: otherA.settingPresent, rawAfter: otherA.rawSetting }));
      }
      if (rel === "Secure Preferences") {
        const otherMacOk = otherB.macPresent ? (otherA.macPresent && otherA.mac === otherB.mac && otherA.mac === OTHER_MAC) : true;
        add(`${tag}.third-party-legacy-mac-preserved`, otherMacOk, JSON.stringify({ before: otherB.mac, after: otherA.mac }));
        if (otherB.encPresent) {
          add(`${tag}.third-party-encrypted-mac-preserved`, otherA.encPresent && otherA.enc === otherB.enc && otherA.enc === OTHER_ENC,
            JSON.stringify({ beforePresent: otherB.encPresent, afterPresent: otherA.encPresent, after: otherA.enc }));
        }
        const baselineMacIds = Object.keys(b.macSettings).filter(id => !removedSettingIds.has(id));
        const badMac = baselineMacIds.filter(id => !hasOwn(a.macSettings, id) || a.macSettings[id] !== b.macSettings[id]);
        add(`${tag}.all-other-legacy-macs-preserved`, badMac.length === 0, JSON.stringify({ preservedIds: baselineMacIds.filter(id => !badMac.includes(id)), changedIds: badMac }));
        const baselineEncIds = Object.keys(b.macEncrypted).filter(id => !removedSettingIds.has(id));
        const badEnc = baselineEncIds.filter(id => !hasOwn(a.macEncrypted, id) || a.macEncrypted[id] !== b.macEncrypted[id]);
        add(`${tag}.all-other-encrypted-macs-preserved`, badEnc.length === 0, JSON.stringify({ preservedIds: baselineEncIds.filter(id => !badEnc.includes(id)), changedIds: badEnc }));
        const removedMac = Object.keys(b.macSettings).some(id => removedSettingIds.has(id));
        const removedEnc = Object.keys(b.macEncrypted).some(id => removedSettingIds.has(id));
        const oursMacAfter = Object.keys(a.macSettings).filter(id => removedSettingIds.has(id));
        const oursEncAfter = Object.keys(a.macEncrypted).filter(id => removedSettingIds.has(id));
        add(`${tag}.no-removed-id-legacy-macs`, oursMacAfter.length === 0, JSON.stringify({ removedMac, oursMacAfter }));
        add(`${tag}.no-removed-id-encrypted-macs`, oursEncAfter.length === 0, JSON.stringify({ removedEnc, oursEncAfter }));
        if (removedMac || removedEnc) {
          add(`${tag}.stale-super-digests-removed`, !a.superMacPresent && !a.superEncryptedHashPresent,
            JSON.stringify({ beforeSuperMacPresent: b.superMacPresent, beforeValue: b.superMac, afterPresent: a.superMacPresent, afterValue: a.superMac,
              beforeEncPresent: b.superEncryptedHashPresent, afterEncPresent: a.superEncryptedHashPresent }));
        } else if (b.superMacPresent || b.superEncryptedHashPresent) {
          add(`${tag}.unrelated-super-digests-preserved`,
            (!b.superMacPresent || (a.superMacPresent && a.superMac === b.superMac)) &&
            (!b.superEncryptedHashPresent || (a.superEncryptedHashPresent && a.superEncryptedHash === b.superEncryptedHash)),
            JSON.stringify({ beforeMac: b.superMac, afterMac: a.superMac, beforeEnc: b.superEncryptedHash, afterEnc: a.superEncryptedHash }));
        } else {
          add(`${tag}.no-super-digest-was-present`, !a.superMacPresent, `before absent, after present=${a.superMacPresent}`);
        }
      }
      if (rel === "Preferences") {
        if (b.keepTest.present) {
          add(`${tag}.unrelated-pref-whorlTestKeep-preserved`, a.keepTest.present && isDeepStrictEqual(a.keepTest.value, b.keepTest.value),
            JSON.stringify({ before: b.keepTest.value, afterPresent: a.keepTest.present, after: a.keepTest.value }));
        }
        const bd = b.rawDocument || {}, ad = a.rawDocument || {};
        const topB = Object.keys(bd).filter(k => k !== "extensions");
        const changed = topB.filter(k => !hasOwn(ad, k) || !isDeepStrictEqual(ad[k], bd[k]));
        add(`${tag}.unrelated-top-level-prefs-unchanged`, changed.length === 0,
          JSON.stringify({ checkedKeys: topB.length, changed }));
        const otherIds = Object.keys(b.rawSettings || {}).filter(id => id !== whorlId && !removedSettingIds.has(id));
        const badOther = otherIds.filter(id => !hasOwn(a.rawSettings, id) || !isDeepStrictEqual(a.rawSettings[id], b.rawSettings[id]));
        add(`${tag}.all-other-settings-preserved`, badOther.length === 0, JSON.stringify({ checked: otherIds, changed: badOther }));
      }
    }
  }
  const resultAfter = JSON.parse(JSON.stringify(after));
  const beforeSnapshot = JSON.parse(JSON.stringify(before));
  return { ok: checks.every(c => c.ok), profile, before: before.inspectedAt, after: after.inspectedAt, checks, beforeSnapshot, afterSnapshot: resultAfter };
}

function main() {
  const { cmd, opts } = parseArgs(process.argv.slice(2));
  const profile = opts.profile;
  if (!profile) throw new Error("--profile is required");
  if (!path.isAbsolute(profile)) throw new Error("--profile must be absolute");
  if (cmd === "inspect") {
    const snap = inspectProfile(profile, opts["whorl-id"]);
    process.stdout.write(JSON.stringify(snap, null, 2));
  } else if (cmd === "inject") {
    if (!opts["whorl-id"]) throw new Error("--whorl-id is required");
    const mode = opts.mode === "other" ? "other" : "whorl";
    process.stdout.write(JSON.stringify(inject(profile, opts["whorl-id"], mode), null, 2));
  } else if (cmd === "verify-clean") {
    if (!opts["whorl-id"] || !opts.before) throw new Error("--whorl-id and --before are required");
    const res = verifyClean(profile, opts["whorl-id"], opts.before);
    process.stdout.write(JSON.stringify(res, null, 2));
    process.exitCode = res.ok ? 0 : 1;
  } else {
    throw new Error(`unknown command: ${cmd ?? "(none)"}`);
  }
}
try { main(); } catch (e) { process.stderr.write(`${e && e.stack || e}\n`); process.exitCode = 1; }
