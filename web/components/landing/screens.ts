import type { ScreenSpec } from "../../scripts/screens-types";

export const screens: ScreenSpec[] = [
  {
    name: "landing-portal", path: "/", as: "signed-out", fullPage: false,
    prepare: async page => {
      await page.locator("[data-portal]").evaluate(portal => {
        window.scrollBy(0, portal.getBoundingClientRect().top - innerHeight * .12);
      });
      await page.waitForFunction(() => {
        const mark = document.querySelector("[data-portal] svg path")!.getBoundingClientRect();
        return mark.width >= 15 && mark.width < 24 && Math.abs(mark.width - mark.height) < 1;
      });
    },
  },
  {
    name: "landing-portal-split", path: "/", as: "signed-out", fullPage: false,
    prepare: async page => {
      await page.locator("[data-portal]").evaluate(portal => {
        const { top, height } = portal.getBoundingClientRect();
        window.scrollBy(0, top + (height - innerHeight) * .42);
      });
      await page.waitForFunction(() => {
        const bands = document.querySelectorAll("[data-portal] svg path");
        return bands.length === 8 && bands[0].getBoundingClientRect().height > innerHeight
          && document.elementFromPoint(innerWidth / 2, innerHeight / 2)?.closest("[data-duet]");
      });
    },
  },
  {
    name: "landing-portal-cover", path: "/", as: "signed-out", fullPage: false,
    prepare: async page => {
      await page.locator("[data-portal]").evaluate(portal => {
        const { top, height } = portal.getBoundingClientRect();
        window.scrollBy(0, top + (height - innerHeight) * 2 / 3);
      });
      await page.waitForFunction(() => {
        const brand = document.querySelector("header a")!.getBoundingClientRect();
        return document.elementFromPoint(brand.left + brand.width / 2, brand.top + brand.height / 2)?.closest("[data-portal]");
      });
      await page.locator("[data-bloom]").evaluate(async bloom => {
        const sheet = new Image(), stencil = new Image();
        sheet.src = "/reading/duet-bloom.webp";
        stencil.src = "/reading/duet-stencil.svg";
        await Promise.all([sheet.decode(), stencil.decode()]);
        const { backgroundImage, backgroundPositionY, opacity, imageRendering } = getComputedStyle(bloom);
        if (imageRendering !== "pixelated" || !getComputedStyle(bloom, "::after").backgroundImage.includes("duet-stencil.svg")) {
          throw new Error("Pixel bloom needs unfiltered colors and a vector stencil");
        }
        if (!backgroundImage.includes("duet-bloom.webp") || parseFloat(backgroundPositionY) < 0 || +opacity <= 0 || +opacity >= 1) {
          throw new Error("Pixel bloom should be blending into Duet");
        }
      });
    },
  },
  {
    name: "landing-hero", path: "/", as: "signed-out", fullPage: false,
    prepare: async page => {
      await page.locator("[data-portal]").evaluate(portal => portal.scrollIntoView({ block: "end" }));
      await page.locator("[data-duet] img").evaluate((image: HTMLImageElement) => image.decode());
      await page.waitForFunction(() => {
        if (matchMedia("(prefers-reduced-motion: reduce)").matches) return true;
        const art = document.querySelector<HTMLElement>("[data-duet]")!;
        const pixels = Math.min(4800, Math.round(art.clientWidth * devicePixelRatio));
        return [...art.querySelectorAll("canvas")].every(layer => layer.width === pixels);
      });
      await page.locator("header a").first().click({ trial: true });
    },
  },
  { name: "landing-pricing", path: "/pricing", as: "signed-out" },
  {
    name: "landing-menu", path: "/", as: "signed-out", widths: [768, 390, 320], fullPage: false,
    prepare: async page => {
      await page.getByRole("button", { name: "Menu" }).click();
      const menu = page.getByRole("dialog", { name: "Menu" });
      await menu.waitFor();
      await menu.evaluate(async panel => {
        await Promise.all(panel.getAnimations().map(animation => animation.finished));
      });
    },
  },
];
