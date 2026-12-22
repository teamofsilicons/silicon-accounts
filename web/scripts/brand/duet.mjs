// Regenerate after changing public/reading/duet.webp with node scripts/brand/duet.mjs.
import { strict as assert } from "node:assert";
import { readFileSync, writeFileSync } from "node:fs";
import { chromium } from "@playwright/test";

const file = name => new URL(`../../public/reading/${name}`, import.meta.url);
const browser = await chromium.launch();
try {
  const page = await browser.newPage();
  const assets = await page.evaluate(async source => {
    const image = new Image();
    image.src = "data:image/webp;base64," + source;
    await image.decode();
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d");
    const encode = quality => canvas.toDataURL("image/webp", quality).split(",")[1];
    const width = 1200, height = 480;
    canvas.width = width;
    canvas.height = height;
    ctx.drawImage(image, 0, 0, width, height);
    const print = encode(.93);

    // The print centers its marks on multiples of five, starting at the origin.
    const cell = 5, cols = width / cell, rows = height / cell;
    ctx.clearRect(0, 0, cols, rows);
    ctx.drawImage(image, .5, .5, cols, rows);
    const { data } = ctx.getImageData(0, 0, cols, rows);
    // Trace the beaks in the original print. Only the flower mixes dots and squares.
    const left = new Path2D("M0 0H776V317L917 412L1011 451L1099 468V533L999 960H0Z");
    const right = new Path2D("M1600 0H2400V960H1400L1310 487V456H1275V446H1345V429L1558 354L1600 273Z");
    let seed = 917;
    const bloom = [];
    for (let i = 0; i < data.length; i += 4) {
      const r = data[i], g = data[i + 1], b = data[i + 2];
      if (!data[i + 3] || Math.min(r, g, b) > 205) continue;
      const col = i / 4 % cols, row = Math.floor(i / 4 / cols);
      const x = col * cell, y = row * cell;
      const grain = (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
      const round = ctx.isPointInPath(left, 2 * x, 2 * y) || (grain > .55 && !ctx.isPointInPath(right, 2 * x, 2 * y));
      const delay = Math.hypot((x - width / 2) * .92, y - 230) / 530 + .16 * grain;
      bloom.push({ col, row, round, delay, ink: `rgb(${r} ${g} ${b})` });
    }

    // Store one lossless color per mark. Only the light changes between frames.
    canvas.width = cols * 3;
    canvas.height = rows * 6;
    ctx.fillStyle = "white";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    for (let i = 0; i < 18; i++) {
      const edge = (i + 1) * .04 * 1.58;
      for (const p of bloom) {
        if (p.delay >= edge) continue;
        const k = 1 - Math.max(0, 1 - (edge - p.delay) / .27) ** 3;
        ctx.fillStyle = p.ink;
        ctx.globalAlpha = k ** 2;
        ctx.fillRect(i % 3 * cols + p.col, Math.floor(i / 3) * rows + p.row, 1, 1);
      }
    }

    // One vector stencil keeps every frame sharp at the display's own resolution.
    const holes = bloom.map(({ col, row, round }) => round
      ? `M${col * 20 + 1} ${row * 20 + 10}a9 9 0 1 1 18 0a9 9 0 1 1-18 0`
      : `M${col * 20 + 1} ${row * 20 + 1}h18v18h-18Z`).join("");
    const stencil = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${cols * 20} ${rows * 20}" preserveAspectRatio="none">
<path fill="white" fill-rule="evenodd" d="M0 0h${cols * 20}v${rows * 20}H0Z${holes}"/>
</svg>\n`;
    return { stencil, print, sheet: encode(1) };
  }, readFileSync(file("duet.webp")).toString("base64"));
  for (const [name, bytes] of [["duet-small.webp", assets.print], ["duet-bloom.webp", assets.sheet]]) {
    const webp = Buffer.from(bytes, "base64");
    assert.equal(webp.toString("ascii", 8, 12), "WEBP");
    if (name === "duet-bloom.webp") assert.ok(webp.includes("VP8L"), "Adjacent marks need lossless color");
    writeFileSync(file(name), webp);
  }
  writeFileSync(file("duet-stencil.svg"), assets.stencil);
} finally {
  await browser.close();
}
