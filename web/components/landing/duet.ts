const glyphs = "1:XC%/S#0i@=|0408>";
const width = 1200, height = 480, cell = 5;
const pixel = 5.35;

// Sample the printed grid once. The WebP stays in place beneath the moving letters.
function sample(image: HTMLImageElement, ctx: CanvasRenderingContext2D) {
  const { canvas } = ctx;
  const cols = width / cell, rows = height / cell;
  canvas.width = cols;
  canvas.height = rows;
  ctx.drawImage(image, 0, 0, cols, rows);
  const { data } = ctx.getImageData(0, 0, cols, rows);
  const letters = [], exchange = [];
  // Keep the same scatter of pixels as the chosen Color exchange study.
  let seed = 682;
  const random = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
  for (let i = 0; i < data.length; i += 4) {
    const r = data[i], g = data[i + 1], b = data[i + 2];
    if (Math.min(r, g, b) > 175) continue;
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
      letter: r * .3 + g * .59 + b * .11 > 145 ? "#162050" : "#fffaec",
    });
  }
  const scale = Math.min(2, Math.max(1, canvas.clientWidth * devicePixelRatio / width));
  canvas.width = width * scale;
  canvas.height = height * scale;
  ctx.scale(scale, scale);
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.font = "500 8.5px " + getComputedStyle(canvas).getPropertyValue("--font-mono");
  return { letters, exchange };
}

export function bindDuet(art: HTMLElement) {
  const image = art.querySelector("img")!;
  const canvas = art.querySelector("canvas")!;
  const ctx = canvas.getContext("2d");
  let points: ReturnType<typeof sample> | undefined;
  let controller: AbortController | undefined;
  let over = false, x = 0, y = 0;
  let frame = 0, last = 0, holdUntil = 0, fading = false;

  function paint(now: number) {
    if (!ctx || !points) return;
    frame = requestAnimationFrame(paint);
    const active = over || now < holdUntil;
    const delta = Math.min(65, now - last);
    if (delta < (active || fading ? 12 : 42)) return;
    last = now;
    const t = now / 1000;
    ctx.clearRect(0, 0, width, height);
    if (active || fading) {
      const attack = 1 - Math.exp(-delta / 63), decay = 1 - Math.exp(-delta / 292);
      fading = false;
      for (const p of points.exchange) {
        const distanceSq = (p.x - x) ** 2 + (p.y - y) ** 2;
        const target = active ? Math.max(0, 1 - distanceSq / 84 ** 2) ** 2 : 0;
        p.heat += (target - p.heat) * (target > p.heat ? attack : decay);
        if (p.heat < .006) continue;
        fading = true;
        ctx.globalAlpha = Math.min(1, p.heat * 1.32);
        ctx.fillStyle = p.ink;
        if (p.blue) ctx.fillRect(p.x - pixel / 2, p.y - pixel / 2, pixel, pixel);
        else {
          ctx.beginPath();
          ctx.arc(p.x, p.y, pixel / 2, 0, Math.PI * 2);
          ctx.fill();
        }
      }
    }
    for (const p of points.letters) {
      const cycle = t * p.rate + p.phase;
      const phase = cycle % 1;
      if (phase >= .34) continue;
      const idle = Math.sin(phase * Math.PI / .34) ** 2;
      const alpha = idle * .73;
      if (alpha < .01) continue;
      ctx.globalAlpha = alpha * .75;
      ctx.fillStyle = p.ink;
      ctx.fillRect(p.x - cell / 2, p.y - cell / 2, cell, cell);
      ctx.globalAlpha = alpha;
      ctx.fillStyle = p.letter;
      ctx.fillText(glyphs[Math.floor(cycle) % glyphs.length], p.x, p.y - idle * .9);
    }
  }

  function move(e: PointerEvent) {
    x = e.offsetX * width / canvas.clientWidth;
    y = e.offsetY * height / canvas.clientHeight;
    over = true;
    if (e.type === "pointerdown" && e.pointerType === "touch") holdUntil = performance.now() + 240;
  }

  function leave(e: PointerEvent) {
    over = false;
    if (e.type === "pointercancel") holdUntil = 0;
  }

  function start() {
    if (!ctx || !image.naturalWidth) return;
    points ??= sample(image, ctx);
    frame = requestAnimationFrame(paint);
  }

  return (visible: boolean) => {
    if (!ctx || visible === Boolean(controller)) return;
    if (!visible) {
      controller?.abort();
      controller = undefined;
      cancelAnimationFrame(frame);
      over = false;
      holdUntil = 0;
      fading = false;
      if (points) for (const p of points.exchange) p.heat = 0;
      ctx.clearRect(0, 0, width, height);
      return;
    }
    controller = new AbortController();
    const { signal } = controller;
    canvas.addEventListener("pointermove", move, { signal });
    canvas.addEventListener("pointerdown", move, { signal });
    canvas.addEventListener("pointerleave", leave, { signal });
    canvas.addEventListener("pointercancel", leave, { signal });
    if (image.complete) start();
    else image.addEventListener("load", start, { once: true, signal });
  };
}
