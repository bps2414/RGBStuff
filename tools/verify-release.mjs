import { createHash, createPublicKey, verify } from "node:crypto";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import assert from "node:assert/strict";

const [dir, repo] = process.argv.slice(2);
const read = (name) => readFileSync(join(dir, name));
const config = JSON.parse(readFileSync("apps/desktop/src-tauri/tauri.conf.json", "utf8"));
const version = config.version;
const exe = `RGBStuff_${version}_x64-setup.exe`;
const files = [exe, exe + ".sig", "latest.json", "rgb-smbus-svc.exe"];
assert.deepEqual(readdirSync(dir).sort(), [...files, "SHA256SUMS.txt"].sort());
const sums = read("SHA256SUMS.txt").toString().trim().split(/\r?\n/);
for (const name of files) {
  const hash = createHash("sha256").update(read(name)).digest("hex");
  assert(sums.includes(hash + "  " + name), "Invalid checksum for " + name);
}
const manifest = JSON.parse(read("latest.json"));
const target = manifest.platforms["windows-x86_64"];
assert.equal(manifest.version, version);
assert.equal(target.url, `https://github.com/${repo}/releases/download/v${version}/${exe}`);
assert.equal(target.signature, read(exe + ".sig").toString().trim());

// Tauri wraps the Minisign public key and signature files in base64.
const decode = (value) => Buffer.from(value, "base64");
const lines = (value) => decode(value).toString().trim().split(/\r?\n/);
const pub = decode(lines(config.plugins.updater.pubkey)[1]);
const [, encoded, comment, global] = lines(target.signature);
const sig = decode(encoded);
assert.equal(sig.subarray(0, 2).toString(), "ED");
assert.deepEqual(pub.subarray(2, 10), sig.subarray(2, 10));
const key = createPublicKey({
  format: "der", type: "spki",
  key: Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), pub.subarray(10)]),
});
const digest = createHash("blake2b512").update(read(exe)).digest();
assert(verify(null, digest, key, sig.subarray(10)), "Invalid installer signature");
assert(comment.startsWith("trusted comment: "));
const signed = Buffer.concat([sig.subarray(10), Buffer.from(comment.slice(17))]);
assert(verify(null, signed, key, decode(global)), "Invalid trusted comment");
console.log("Verified RGBStuff", version);
