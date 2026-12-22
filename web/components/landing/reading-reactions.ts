import styles from "./reading.module.css";

// Each scene has its own duration. Its beats are fractions of that duration.
function progress(t: number, start: number, end: number) {
  return Math.max(0, Math.min(1, (t - start) / (end - start)));
}

export function smooth(t: number, start: number, end: number) {
  const x = progress(t, start, end);
  return x * x * (3 - 2 * x);
}

function beat(t: number, start: number, peak: number, end: number) {
  return smooth(t, start, peak) * (1 - smooth(t, peak, end));
}

function pop(t: number, start: number, peak: number, hold: number, end: number) {
  const rise = 1 - (1 - progress(t, start, peak)) ** 3;
  return rise * (1 - smooth(t, hold, end));
}

function orbit(effect: SVGSVGElement) {
  const comet = effect.querySelector<SVGGElement>("[data-comet]")!;
  const trail = effect.querySelector<SVGPathElement>("[data-trail]")!;
  // Project the star and its trailing arc onto the same tilted ellipse.
  function point(angle: number) {
    const x = Math.cos(angle), y = Math.sin(angle);
    return `${50 + 25 * x + 7 * y} ${50 - 18 * x + 14 * y}`;
  }
  return (t: number) => {
    const angle = (-171 + 385 * smooth(t, 0, 1)) * Math.PI / 180;
    const size = pop(t, .03, .26, .72, .99);
    effect.style.zIndex = Math.sin(angle) < -.25 ? "-1" : "1";
    comet.setAttribute("transform", `translate(${point(angle)}) rotate(${angle * 25}) scale(${.85 * size})`);
    let arc = "M";
    for (let i = 0; i <= 12; i++) arc += point(angle - 1.48 * size * (1 - i / 12)) + " ";
    trail.setAttribute("d", arc);
    trail.style.opacity = String(size);
  };
}

function highFive(effect: SVGSVGElement, picture: HTMLElement | SVGSVGElement) {
  const left = picture.querySelector<SVGPathElement>(`.${styles.orange}`)!;
  const right = picture.querySelector<SVGPathElement>(`.${styles.blueCursor}`)!;
  const rays = effect.querySelector<SVGGElement>("[data-rays]")!;
  const flash = effect.querySelector<SVGGElement>("[data-flash]")!;
  return (t: number) => {
    const pull = beat(t, 0, .12, .27), touch = beat(t, .12, .253, .395), rebound = beat(t, .25, .44, .88);
    const x = -6 * pull + 7 * touch - 5.3 * rebound;
    const angle = 13 * touch - 5 * rebound;
    left.style.translate = `${x}px ${5.8 * touch - 3 * rebound}px`;
    right.style.translate = `${-x}px ${-7.5 * touch + 1.4 * rebound}px`;
    left.style.rotate = `${angle}deg`;
    right.style.rotate = `${-angle}deg`;
    const burst = progress(t, .207, .721);
    rays.setAttribute("transform", `translate(50 33) scale(${1 - .72 * (1 - burst) ** 3}) translate(-50 -33)`);
    rays.style.opacity = String(Math.sin(Math.PI * burst));
    flash.style.scale = String(beat(t, .185, .27, .57));
  };
}

function fan(effect: SVGSVGElement, picture: HTMLElement | SVGSVGElement) {
  const cards = effect.querySelectorAll<SVGGElement>("[data-card]");
  return (t: number) => {
    const open = pop(t, .05, .4, .52, .945);
    effect.style.opacity = String(Math.min(1, open * 4));
    cards.forEach((card, i) => {
      const side = i ? open : -open;
      card.setAttribute("transform", `translate(${50 + 7 * side} ${48 - 7 * open}) rotate(${24 * side}) scale(.94)`);
    });
    picture.style.rotate = `${-7 * open}deg`;
    picture.style.translate = `0 ${11 * open}%`;
  };
}

function liftOff(effect: SVGSVGElement, picture: HTMLElement | SVGSVGElement) {
  const arrow = effect.parentElement!.querySelector<HTMLElement>(`.${styles.arrow}`)!;
  return (t: number) => {
    const launch = beat(t, .04, .33, .81);
    const lift = beat(t, .07, .36, .79);
    const streak = pop(t, .14, .26, .38, .69);
    arrow.style.translate = `${32 * launch}% ${-32 * launch}%`;
    arrow.style.scale = String(1 + .12 * launch);
    picture.style.rotate = `${-5 * lift}deg`;
    picture.style.translate = `0 ${-5 * lift}%`;
    effect.style.opacity = String(streak);
    effect.style.scale = String(streak);
  };
}

const reactions = {
  orbit: { duration: 880, prepare: orbit },
  "high-five": { duration: 680, prepare: highFive },
  fan: { duration: 760, prepare: fan },
  "lift-off": { duration: 720, prepare: liftOff },
};

/** Only run a frame loop during clicks. Native links can take focus away mid-flight. */
export function bindReadingReactions(section: HTMLElement, reduced: MediaQueryList) {
  const active = new Map<HTMLElement, (delta: number) => boolean>();
  let frame = 0, previous = 0;

  function tick(now: number) {
    const delta = Math.max(0, now - previous);
    previous = now;
    active.forEach((advance, el) => {
      if (advance(delta)) {
        el.removeAttribute("data-playing");
        active.delete(el);
      }
    });
    frame = active.size ? requestAnimationFrame(tick) : 0;
  }

  function resume() {
    cancelAnimationFrame(frame);
    frame = 0;
    previous = performance.now();
    if (reduced.matches) tick(previous);
    else if (active.size && !document.hidden) frame = requestAnimationFrame(tick);
  }

  function play(event: MouseEvent) {
    const el = event.currentTarget;
    if (!(el instanceof HTMLElement) || reduced.matches || active.has(el)) return;
    const { duration, prepare } = reactions[el.dataset.reaction as keyof typeof reactions];
    const picture = el.querySelector<HTMLElement | SVGSVGElement>("[data-picture]")!;
    const render = prepare(el.querySelector<SVGSVGElement>(`.${styles.effect}`)!, picture);
    let elapsed = 0;
    // Keep hover on the outer element. Individual transforms add to it and end at identity.
    const advance = (delta: number) => {
      elapsed += delta;
      const t = reduced.matches ? 1 : Math.min(1, elapsed / duration);
      picture.style.scale = String(1 - .125 * beat(t, 0, .093, .25) + .098 * beat(t, .087, .292, .57)
        - .022 * beat(t, .43, .6, .73) + .012 * beat(t, .59, .755, .97));
      render(t);
      return t === 1;
    };
    advance(0);
    el.setAttribute("data-playing", "");
    active.set(el, advance);
    if (!frame) resume();
  }

  const icons = section.querySelectorAll<HTMLElement>("[data-reaction]");
  icons.forEach(icon => icon.addEventListener("click", play));
  document.addEventListener("visibilitychange", resume);
  reduced.addEventListener("change", resume);
  return () => {
    icons.forEach(icon => icon.removeEventListener("click", play));
    document.removeEventListener("visibilitychange", resume);
    reduced.removeEventListener("change", resume);
    cancelAnimationFrame(frame);
  };
}
