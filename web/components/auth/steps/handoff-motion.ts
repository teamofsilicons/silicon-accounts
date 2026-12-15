/** One line. All three beats use the same elapsed clock, including on a missed frame. */
// Let the page settle, reveal the cards left to right, then hold the whole fan still.
const FIRST_CARD = 140, FADE = 260, MAX_STAGGER = 300, HOLD = 400;
const GATHER = FIRST_CARD + FADE + MAX_STAGGER + HOLD;
const COLLECT = 870, SEND = GATHER + COLLECT + 140, RECEIVE = SEND + 1000 + 140;
const SEAL_MS = 1320, SEAL_STAGGER = 50, SEAL_TICKS = 1600, LATCH_TICK = 1130;
const LOCK_HOLD_MS = 1500;
export const MOTION_MS = RECEIVE + SEAL_MS;
export const SENDER = 113, FORK = 280;
const mix = (a: number, b: number, t: number) => a + (b - a) * t;
const progress = (t: number, a: number, b: number) => Math.max(0, Math.min(1, (t - a) / (b - a)));
function ease(t: number, a: number, b: number) {
  const x = progress(t, a, b);
  return x * x * (3 - 2 * x);
}
const pulse = (t: number, a: number, peak: number, b: number) => ease(t, a, peak) - ease(t, peak, b);
const collectionAt = (ms: number) => progress(ms, GATHER, GATHER + COLLECT);

export interface Target { x: number; y: number; size: number; grouped?: boolean }

export function logoWidth(target: Target, count: number) {
  return target.size / 44 * (target.grouped ? 29.3 : count === 1 ? 47.84 : 55.2);
}

export function targetsFor(count: number): Target[] {
  if (count === 2) return [-37, 37].map(y => ({ x: 355, y, size: 31.5 }));
  if (count === 3) return [-58, 0, 58].map(y => ({ x: y ? 366 : 347, y, size: 24.5 }));
  if (count >= 4) return [{ x: 359, y: 0, size: 52, grouped: true }];
  return [{ x: 351, y: 0, size: 44 }];
}

/** Start the final hold at contact, even when several locks close in sequence. */
export function handoffTiming(cards: number, targets: number) {
  const startAt = cards ? 0 : GATHER;
  const lastDelay = (targets - 1) * SEAL_STAGGER;
  const closedAt = RECEIVE + lastDelay + (SEAL_MS - lastDelay) * LATCH_TICK / SEAL_TICKS;
  return { startAt, redirectAfter: Math.ceil(closedAt) - startAt + LOCK_HOLD_MS };
}

/** The outside cards move first. Narrow the fan for six or seven permissions. */
export function cardAt(ms: number, i: number, count: number) {
  const stagger = Math.min(90, MAX_STAGGER / Math.max(1, count - 1));
  const start = FIRST_CARD + i * stagger;
  const middle = (count - 1) / 2;
  const order = 2 * Math.min(i, count - 1 - i) + Number(i > middle);
  const t = collectionAt(ms) - .056 * order;
  const f = progress(t, .12, .67 + .049 * (5 - count));
  const shift = pulse(t, .018, .176, .365);
  const gather = ease(f, .014, .62), sink = ease(f, .37, 1);
  const angle = (i - middle) * Math.min(.563, 2.65 / Math.max(1, count - 1)) * (1 - .89 * gather + .04 * shift);
  const distance = 72 + 3 * shift - 69 * sink;
  const scale = (1 - .19 * gather - .35 * sink) * (count > 5 ? .84 : 1);
  return {
    x: SENDER + Math.sin(angle) * distance, y: -Math.cos(angle) * distance,
    angle: angle * 180 / Math.PI, scale, hit: pulse(f, .46, .78, 1),
    opacity: f === 1 ? 0 : ease(ms, start, start + FADE),
  };
}

export function transferAt(ms: number, fork: boolean) {
  const s = progress(ms, SEND, RECEIVE - 140);
  const travel = .401 * ease(s, .043, .411) + .198 * ease(s, .14, .86) + .401 * ease(s, .59, .957);
  const center = 232 + 110 * (travel - .5) - (fork ? 29 * ease(s, .56, .886) : 0);
  return {
    s, center, enter: ease(s, .156, .438), exit: ease(s, .632, .873),
    seam: ease(s, .282, .442) - ease(s, .648, .773),
    slot: ease(s, .349, .478) - ease(s, .57, .701),
    shine: ease(s, .176, .312) - ease(s, .327, .487),
    pop: pulse(s, .411, .483, .565),
    visible: ease(collectionAt(ms), .735, .972) * (1 - ease(ms, RECEIVE, RECEIVE + 180)),
  };
}

// The short arm becomes the fixed leg. Both poses have matching endpoints and two cubic curves.
const check = [-17, 0, -11, 6, -8, 9, -6, 11, -4.8, 10, -2, 7, 2, 3, 7, -2, 17, -12];
const shackle = [-10, 2, -10, -13, -10, -19, -5.4, -23, 0, -23, 5.4, -23, 10, -19, 10, -13, 10, -9];

export function sealAt(ms: number, index = 0, count = 1) {
  const local = progress(ms - RECEIVE - index * SEAL_STAGGER, 0, SEAL_MS - (count - 1) * SEAL_STAGGER);
  const t = SEAL_TICKS * local;
  const lift = pulse(t, 553, 746, 982), press = pulse(t, 474, 571, 734);
  const b = progress(t, 597, 900), bend = b ** 3 * (b * (b * 6 - 15) + 10);
  const body = ease(t, 690, 924);
  const hit = pulse(t, 1092, 1144, 1240), bounce = pulse(t, 1144, 1235, 1450);
  const reveal = 1 - (1 - progress(t, 96, 328)) ** 3;
  const p = check.map((v, i) => mix(v, shackle[i], bend));
  p[6] -= 2 * lift;
  p[8] -= 2 * lift;
  return {
    stroke: 'M' + p.slice(0, 2).join(' ') + 'L' + p.slice(2, 4).join(' ') + 'C' + p.slice(4, 16).join(' ') + 'L' + p.slice(16).join(' '),
    latch: 9 * progress(t, 1030, LATCH_TICK) ** 2 - .68 * bounce,
    body, bodyX: mix(p[0], 0, body), bodyY: mix(p[1], 7, body),
    reveal, draw: ease(t, 91, 310), width: mix(6.5, 5.1, bend), blur: (1 - reveal) * 3 + .85 * lift,
    scale: (.74 + .26 * reveal + .057 * pulse(t, 178, 305, 443)) * (1 - .112 * lift),
    y: 1.8 * press - 6.4 * lift + 1.4 * pulse(t, 900, 978, 1047) + 2.4 * hit - .6 * bounce,
    green: ease(t, 0, 264), fade: ease(t, 0, 218), received: pulse(local, .007, .153, .309),
    hit, bounce, t,
  };
}

const set = (el: Element, key: string, value: string | number) => el.setAttribute(key, String(value));
const part = (root: Element, name: string) => root.querySelector<SVGElement>('[data-part="' + name + '"]')!;
const move = (el: Element, x: number, y: number, sx: number, sy = sx) =>
  set(el, "transform", "translate(" + x + " " + y + ") scale(" + sx + " " + sy + ")");
function soften(el: HTMLElement | SVGElement, opacity: number, blur: number) {
  el.style.opacity = String(opacity);
  el.style.filter = blur > .01 && opacity > 0 ? "blur(" + blur + "px)" : "none";
}

/** A normalized dash draws and erases the same path, including arms of unequal length. */
function span(path: SVGElement, start: number, end: number) {
  set(path, "opacity", end > start ? 1 : 0);
  set(path, "stroke-dasharray", Math.max(0, end - start) + " 2");
  set(path, "stroke-dashoffset", -start);
}

function bindTarget(root: HTMLElement, node: Target, index: number, count: number) {
  const group = part(root, "target-" + index), badge = part(group, "green");
  const seal = part(group, "seal"), stroke = part(group, "stroke"), body = part(group, "body");
  const logos = Array.from(root.querySelectorAll<HTMLElement>('[data-target="' + index + '"]'));
  const units = 100 / logoWidth(node, count);
  const arm = part(root, "arm-" + index), dot = part(root, "dot-" + index);
  return (ms: number, s: number) => {
    const mark = sealAt(ms, index, count);
    const land = pulse(s, .711 + .009 * index, .879 + .013 * index, .996);
    const x = node.x + 1.6 * land, y = node.y + 18 * .017 * mark.hit;
    const scale = 1 + .83 * (-.038 * land + .058 * mark.received + .029 * mark.hit - .01 * mark.bounce);
    const size = scale * (node.grouped ? 1 - .153 * mark.green : 1) * node.size / 44;
    move(group, x, y, size * (1 + .017 * mark.hit), size * (1 - .017 * mark.hit));
    set(badge, "opacity", mark.green);
    logos.forEach((logo, i) => {
      const fade = node.grouped ? ease(mark.t, 7 * i, 184 + 12 * i) : mark.fade;
      const d = node.grouped ? (16.95 + .67 * pulse(s, .728 + .025 * i, .817 + .028 * i, 1)) * (1 - .45 * fade) * size : 0;
      const dx = (x - node.x + (i % 2 ? d : -d)) * units;
      const dy = (y - node.y + (i < 2 ? -d : d)) * units;
      logo.style.transform = `translate(${dx}%, ${dy}%) scale(${scale * (1 - .1 * fade)})`;
      soften(logo, 1 - fade, (node.grouped ? 3.65 : 5) * size * fade);
    });
    soften(seal, mark.reveal, mark.blur);
    const k = mark.scale * (count === 1 ? 1.02 : 1.16);
    move(seal, 0, mark.y, k * (1 + .052 * mark.hit), k * (1 - .081 * mark.hit));
    set(stroke, "d", mark.stroke);
    set(stroke, "stroke-width", mark.width);
    set(stroke, "transform", "translate(0 " + mark.latch + ")");
    span(stroke, 0, mark.draw);
    move(body, mark.bodyX, mark.bodyY, mark.body);
    const tip = x - node.size * (1 - .038 * .83 * land);
    if (count > 1) {
      const delay = index * .01;
      const ratio = (tip - FORK) / (node.x - node.size - FORK);
      move(arm, FORK * (1 - ratio), 0, ratio, 1);
      span(arm, ease(s, .89 + delay * .45, .979 + delay * .79), ease(s, .649 + delay, .827 + delay));
      set(dot, "cx", tip);
      set(dot, "r", 2.9 * ease(s, .804 + delay, .868 + delay) + .44 * pulse(s, .85, .89, .99));
    }
    return tip;
  };
}

/** Bind the illustration once. No layout reads or React renders on the animation clock. */
export function handoffPainter(root: HTMLElement, targets: Target[]) {
  const cards = Array.from(root.querySelectorAll<SVGElement>("[data-scope]"));
  const sender = part(root, "sender"), team = root.querySelector<HTMLElement>("[data-team]")!;
  const thread = part(root, "thread"), lock = part(root, "lock"), seam = part(root, "seam"), slot = part(root, "slot");
  const traces = root.querySelectorAll<SVGElement>("[data-trace]"), shine = part(root, "shine");
  const lead = part(root, "lead"), tail = part(root, "tail"), tip = part(root, "tip");
  const fork = targets.length > 1;
  const receivers = targets.map((node, i) => bindTarget(root, node, i, targets.length));

  return (ms: number) => {
    let press = 0;
    cards.forEach((el, i) => {
      const card = cardAt(ms, i, cards.length);
      set(el, "opacity", card.opacity);
      set(el, "transform", "translate(" + card.x + " " + card.y + ") rotate(" + card.angle + ") scale(" + card.scale + ")");
      press += card.hit;
    });
    press = Math.min(1, press * .65);
    const f = transferAt(ms, fork);
    const { s, center, visible } = f;
    const release = pulse(s, 0, .105, .288), pack = pulse(collectionAt(ms), .72, .842, .984);
    const scale = 1 + .83 * (.032 * press - .054 * release + .031 * pack);
    move(sender, SENDER, 0, scale);
    team.style.transform = "scale(" + scale * (1 - .037 * press) + ")";
    const ends = receivers.map(draw => draw(ms, s));
    set(thread, "opacity", visible);
    if (visible === 0) return;

    const start = SENDER + 44 * scale, end = fork ? FORK : ends[0];
    const incoming = ease(s, .008, .19), retract = ease(s, .275, .494);
    const outgoing = ease(s, .55, fork ? .668 : .772), erase = ease(s, fork ? .862 : .861, fork ? .895 : .992);
    set(lead, "x1", mix(start, center - 18, retract));
    set(lead, "x2", mix(start, center - 18, incoming));
    set(lead, "stroke-width", 3.85 * (1 - retract));
    set(tail, "x1", mix(center + 18, end, erase));
    set(tail, "x2", mix(center + 18, end, outgoing));
    set(tail, "stroke-width", (fork ? 3.35 : 3.85) * outgoing * (1 - erase));
    set(tip, "cx", s < .5 ? start : end);
    set(tip, "r", s < .5 ? 3.35 * (1 - incoming) : fork ? 0 : 3.35 * erase);

    move(lock, center, 0, 1, 1 - .04 * f.pop);
    set(lock, "stroke-width", 3.95 + .36 * f.pop);
    traces.forEach(path => span(path, f.exit, f.enter));
    set(shine, "opacity", .87 * f.shine);
    set(seam, "x1", s > .58 ? 10.55 - 21.1 * f.seam : -10.55);
    set(seam, "x2", s > .58 ? 10.55 : -10.55 + 21.1 * f.seam);
    set(seam, "opacity", f.seam > 0 ? 1 : 0);
    move(slot, 0, 4.7, .886 * f.slot + .082 * f.pop);
  };
}
