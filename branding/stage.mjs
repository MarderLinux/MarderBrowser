// Render the original SVG with the target engine and reuse the ESR jar manifests.
import { access, copyFile, cp, mkdir, mkdtemp, readFile, rename, rm, rmdir, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../ai/mcp/browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const [source, binary, work] = process.argv.slice(2);
if (!source || !binary || !work) throw new Error("Usage: node stage.mjs SOURCE BROWSER WORK");

async function render(browser, svg) {
  const { contexts } = await browser.send("browsingContext.getTree", { maxDepth: 0 });
  if (contexts[0]?.url !== "about:blank") throw new Error("Expected an empty rendering tab");
  const sizes = [16, 22, 24, 32, 48, 64, 128, 192, 256, 384];
  const result = await browser.send("script.callFunction", {
    target: { context: contexts[0].context, sandbox: "branding" },
    awaitPromise: true,
    arguments: [
      { type: "string", value: svg },
      { type: "string", value: JSON.stringify(sizes) },
    ],
    functionDeclaration: (async function (source, requested) {
      const logo = new Image();
      logo.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(source);
      await logo.decode();
      const small = new Image();
      const drawing = new DOMParser().parseFromString(source, "image/svg+xml");
      const lines = drawing.querySelector("g");
      lines.setAttribute("stroke", lines.getAttribute("fill"));
      lines.setAttribute("stroke-width", "5");
      lines.setAttribute("stroke-linejoin", "round");
      const heavier = new XMLSerializer().serializeToString(drawing);
      small.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(heavier);
      await small.decode();
      const images = {};
      function draw(name, width, height, size) {
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = height;
        const context = canvas.getContext("2d");
        context.drawImage(size <= 32 ? small : logo, (width - size) / 2, (height - size) / 2, size, size);
        images[name] = canvas.toDataURL("image/png").split(",")[1];
      }
      for (const size of JSON.parse(requested)) draw(size, size, size, size);
      draw("about", 300, 236, 228);
      return JSON.stringify(images);
    }).toString(),
  });
  if (result.type !== "success") throw new Error("SVG rendering failed");
  const images = JSON.parse(result.result.value);
  for (const [key, data] of Object.entries(images)) {
    const png = Buffer.from(data, "base64");
    const width = key === "about" ? 300 : Number(key);
    const height = key === "about" ? 236 : width;
    if (png.toString("ascii", 1, 4) !== "PNG" || png.readUInt32BE(16) !== width ||
        png.readUInt32BE(20) !== height) throw new Error("Unexpected PNG dimensions");
    images[key] = png;
  }
  return images;
}

function documentIcon(png) {
  const header = Buffer.alloc(22);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(1, 4);
  header[6] = 32;
  header[7] = 32;
  header.writeUInt16LE(1, 10);
  header.writeUInt16LE(32, 12);
  header.writeUInt32LE(png.length, 14);
  header.writeUInt32LE(header.length, 18);
  return Buffer.concat([header, png]);
}

async function prepare(output, template) {
  await cp(join(here, "marder"), output, { recursive: true });
  for (const file of ["moz.build", "content/moz.build", "locales/moz.build",
    "locales/jar.mn", "content/jar.mn"]) {
    await copyFile(join(template, file), join(output, file));
  }
  const svg = await readFile(join(here, "marder.svg"), "utf8");
  const content = join(output, "content");
  await writeFile(join(content, "about-logo.svg"), svg);
  await writeFile(join(content, "document_pdf.svg"), svg);
  for (const name of ["about-wordmark.svg", "firefox-wordmark.svg"]) {
    await copyFile(join(here, "wordmark.svg"), join(content, name));
  }
  const browser = await launch(binary, work, () => {}, { test: true });
  let images;
  try {
    images = await render(browser, svg);
  } finally {
    await browser.stop();
  }
  for (const size of [16, 22, 24, 32, 48, 64, 128, 256]) {
    await writeFile(join(output, "default" + size + ".png"), images[size]);
  }
  await writeFile(join(output, "document.ico"), documentIcon(images[32]));
  await writeFile(join(content, "about.png"), images.about);
  for (const name of ["about-logo", "about-logo-private"]) {
    await writeFile(join(content, name + ".png"), images[192]);
    await writeFile(join(content, name + "@2x.png"), images[384]);
  }
  const manifest = await readFile(join(content, "jar.mn"), "utf8");
  for (const line of manifest.split("\n")) {
    if (!line.trim().startsWith("content/branding/")) continue;
    const [target, mapped] = line.trim().split(/\s+/);
    const file = mapped ? mapped.slice(1, -1) : target.slice("content/branding/".length);
    await access(join(content, file));
  }
}

const root = resolve(source, "browser/branding");
const output = join(root, "marder");
await access(join(root, "branding-common.mozbuild"));
await mkdir(output);
const staging = await mkdtemp(join(root, ".marder-"));
try {
  await prepare(staging, join(root, "unofficial"));
} catch (error) {
  await rm(staging, { recursive: true, force: true });
  await rmdir(output);
  throw error;
}
await rmdir(output);
await rename(staging, output);
