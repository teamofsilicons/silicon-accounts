import { smooth } from "./reading-reactions";

const glyphs = "1:XC%/S#0i@=|0408>";
const width = 1200, height = 480, cell = 5;
const glyphSize = 40;
const pixel = 5.35;
const bloomEnd = .8;

// The sheet is baked by scripts/brand/duet.mjs. Blend adjacent tiles at any scroll speed.
function position(i: number) {
  return i < 0 ? "0% -100%" : `${i % 3 * 50}% ${Math.floor(i / 3) * 20}%`;
}

function sample(image: HTMLImageElement) {
  const cols = width / cell, rows = height / cell;
  const alphabet = document.createElement("canvas");
  const pen = alphabet.getContext("2d")!;
  pen.drawImage(image, .5, .5, cols, rows);
  const { data } = pen.getImageData(0, 0, cols, rows);
  const letters = [], exchange = [];
  // Keep the same scatter of pixels as the chosen Color exchange study.
  let seed = 682;
  const random = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
  for (let i = 0; i < data.length; i += 4) {
    const r = data[i], g = data[i + 1], b = data[i + 2];
    if (!data[i + 3] || Math.min(r, g, b) > 175) continue;
    const x = (i / 4 % cols) * cell, y = Math.floor(i / 4 / cols) * cell;
    const phase = random() * 32, rate = .24 + random() * .063;
    const grain = random(), shade = random();
    if (grain <= .13) {
      // The birds borrow each other's marks. The flower gets both.
      const blue = x < 510 || (x < 690 && shade < .5);
      const ink = blue ? (shade > .73 ? "#45d6ff" : "#1549ef") : (shade > .73 ? "#ffba26" : "#ff5021");
      exchange.push({ x, y, blue, ink, heat: 0 });
    }
    if (random() < .115) letters.push({
      x, y, phase, rate,
      ink: `rgb(${r} ${g} ${b})`,
      row: r * .3 + g * .59 + b * .11 > 145 ? 0 : glyphSize,
    });
  }
  // Rasterize the alphabet once so the first live frame never has to shape text.
  alphabet.width = glyphs.length * glyphSize;
  alphabet.height = 2 * glyphSize;
  pen.scale(glyphSize / 10, glyphSize / 10);
  pen.textAlign = "center";
  pen.textBaseline = "middle";
  pen.font = "500 8.5px " + getComputedStyle(image).getPropertyValue("--font-mono");
  for (let i = 0; i < glyphs.length; i++) {
    pen.fillStyle = "#162050";
    pen.fillText(glyphs[i], 10 * i + 5, 5);
    pen.fillStyle = "#fffaec";
    pen.fillText(glyphs[i], 10 * i + 5, 15);
  }
  return { letters, exchange, alphabet };
}

export function bindDuet(art: HTMLElement, signal: AbortSignal) {
  const image = art.querySelector("img")!;
  const source = art.querySelector("source")!;
  const bloom = art.querySelector<HTMLElement>("[data-bloom]")!;
  const next = bloom.firstElementChild as HTMLElement;
  const canvas = art.querySelector<HTMLCanvasElement>("[data-ink]")!;
  const ctx = canvas.getContext("2d");
  const letters = art.querySelector<HTMLCanvasElement>("[data-letters]")!.getContext("2d");
  let points: ReturnType<typeof sample> | undefined;
  let preparing = false, tile = -1;
  let progress = -1;
  let over = false, x = 0, y = 0;
  let frame = 0, timer = 0, last = 0, holdUntil = 0;

  function queue() {
    if (!frame && progress >= bloomEnd) frame = requestAnimationFrame(exchange);
  }

  function exchange(now: number) {
    frame = 0;
    if (!ctx || !points || progress < bloomEnd) return;
    const active = over || now < holdUntil;
    const delta = Math.min(65, now - last);
    last = now;
    ctx.clearRect(0, 0, width, height);
    const attack = 1 - Math.exp(-delta / 63), decay = 1 - Math.exp(-delta / 292);
    let changing = false;
    for (const p of points.exchange) {
      const distanceSq = (p.x - x) ** 2 + (p.y - y) ** 2;
      const target = active ? Math.max(0, 1 - distanceSq / 84 ** 2) ** 2 : 0;
      p.heat += (target - p.heat) * (target > p.heat ? attack : decay);
      if (Math.abs(target - p.heat) > .006) changing = true;
      if (p.heat < .006) continue;
      ctx.globalAlpha = Math.min(1, p.heat * 1.32);
      ctx.fillStyle = p.ink;
      if (p.blue) ctx.fillRect(p.x - pixel / 2, p.y - pixel / 2, pixel, pixel);
      else {
        ctx.beginPath();
        ctx.arc(p.x, p.y, pixel / 2, 0, Math.PI * 2);
        ctx.fill();
      }
    }
    if (changing || now < holdUntil) queue();
  }

  // A moving pointer should never redraw the lettering at the display's refresh rate.
  function shimmer() {
    if (!letters || !points || progress < bloomEnd) return;
    const t = performance.now() / 1000;
    letters.clearRect(0, 0, width, height);
    for (const p of points.letters) {
      const cycle = t * p.rate + p.phase;
      const phase = cycle % 1;
      if (phase >= .34) continue;
      const idle = Math.sin(phase * Math.PI / .34) ** 2;
      const alpha = idle * .73;
      if (alpha < .01) continue;
      letters.globalAlpha = alpha * .75;
      letters.fillStyle = p.ink;
      letters.fillRect(p.x - cell / 2, p.y - cell / 2, cell, cell);
      letters.globalAlpha = alpha;
      const col = Math.floor(cycle) % glyphs.length * glyphSize;
      letters.drawImage(points.alphabet, col, p.row, glyphSize, glyphSize, p.x - 5, p.y - 5 - idle * .9, 10, 10);
    }
    timer = window.setTimeout(shimmer, 80);
  }

  function move(e: PointerEvent) {
    if (progress < bloomEnd) return;
    queue();
    x = e.offsetX * width / canvas.clientWidth;
    y = e.offsetY * height / canvas.clientHeight;
    over = true;
    if (e.type === "pointerdown" && e.pointerType === "touch") holdUntil = performance.now() + 240;
  }

  function leave(e: PointerEvent) {
    over = false;
    if (e.type === "pointercancel") holdUntil = 0;
    queue();
  }

  // Match the resting print's device pixels, up to the largest source. Never resize during the zoom.
  function fitInk() {
    const size = art.clientWidth;
    // WebKit can keep the phone source when a window moves to a larger display.
    source.sizes = `${size}px`;
    const pixels = Math.min(4 * width, Math.round(size * window.devicePixelRatio));
    for (const layer of [ctx, letters]) {
      if (!layer || layer.canvas.width === pixels) continue;
      layer.canvas.width = pixels;
      layer.canvas.height = Math.round(pixels * height / width);
      layer.scale(pixels / width, layer.canvas.height / height);
    }
  }

  function prepare() {
    if (preparing || progress < 0 || !image.complete || !image.naturalWidth) return;
    preparing = true;
    image.decode().then(() => {
      if (signal.aborted || !letters) return;
      const warm = () => {
        if (signal.aborted) return;
        points = sample(image);
        fitInk();
        window.addEventListener("resize", fitInk, { signal });
        if (progress >= bloomEnd) {
          shimmer();
          if (over) queue();
        }
      };
      if (window.requestIdleCallback) window.requestIdleCallback(warm, { timeout: 1000 });
      else window.setTimeout(warm, 0);
    }).catch(() => {
      // A resize can interrupt decode. The replacement source will fire load.
      preparing = false;
    });
  }

  image.addEventListener("load", prepare, { signal });
  canvas.addEventListener("pointermove", move, { signal });
  canvas.addEventListener("pointerdown", move, { signal });
  canvas.addEventListener("pointerleave", leave, { signal });
  canvas.addEventListener("pointercancel", leave, { signal });

  return (entry: number) => {
    if (entry === progress) return;
    const wasLive = progress >= bloomEnd;
    progress = entry;
    prepare();
    if (entry >= bloomEnd) {
      if (!wasLive) bloom.style.opacity = "0";
      clearTimeout(timer);
      if (points) timer = window.setTimeout(shimmer, 80);
      return;
    }
    if (wasLive) {
      clearTimeout(timer);
      cancelAnimationFrame(frame);
      frame = 0;
      over = false;
      holdUntil = 0;
      if (points) for (const p of points.exchange) p.heat = 0;
      ctx?.clearRect(0, 0, width, height);
      letters?.clearRect(0, 0, width, height);
    }
    if (entry < 0) return;
    const key = Math.max(0, Math.min(18, entry / .04 - 1));
    const index = Math.floor(key);
    if (tile !== index) {
      tile = index;
      bloom.style.backgroundPosition = position(tile - 1);
      next.style.backgroundPosition = position(tile);
    }
    next.style.opacity = String(key - index);
    bloom.style.opacity = String(1 - smooth(entry, .59, bloomEnd));
  };
}
