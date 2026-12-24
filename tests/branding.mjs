import assert from "node:assert/strict";
import { access, readFile } from "node:fs/promises";
import { join, resolve } from "node:path";

const directory = process.argv[2];
if (!directory) throw new Error("Usage: node tests/branding.mjs GENERATED_BRANDING_DIRECTORY");
const root = resolve(directory);
const pngSignature = "89504e470d0a1a0a";

async function checkPng(file, width, height = width) {
  const image = await readFile(join(root, file));
  assert.equal(image.subarray(0, 8).toString("hex"), pngSignature, file);
  assert.equal(image.readUInt32BE(16), width, file);
  assert.equal(image.readUInt32BE(20), height, file);
}

for (const size of [16, 22, 24, 32, 48, 64, 128, 256]) {
  await checkPng(`default${size}.png`, size);
}
for (const name of ["about-logo", "about-logo-private"]) {
  await checkPng(`content/${name}.png`, 192);
  await checkPng(`content/${name}@2x.png`, 384);
}
await checkPng("content/about.png", 300, 236);
const icon = await readFile(join(root, "document.ico"));
assert.equal(icon.readUInt16LE(2), 1);
assert.equal(icon[6], 32);
assert.equal(icon[7], 32);

const brand = await readFile(join(root, "locales/en-US/brand.ftl"), "utf8");
assert.match(brand, /-brand-full-name = Marder Browser/);
const manifest = await readFile(join(root, "content/jar.mn"), "utf8");
for (const line of manifest.split("\n")) {
  if (!line.trim().startsWith("content/branding/")) continue;
  const [target, mapped] = line.trim().split(/\s+/);
  const file = mapped ? mapped.slice(1, -1) : target.slice("content/branding/".length);
  await access(join(root, "content", file));
}
console.log("Generated branding checks passed");
