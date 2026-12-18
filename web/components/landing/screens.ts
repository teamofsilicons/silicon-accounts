import type { ScreenSpec } from "../../scripts/screens-types";

export const screens: ScreenSpec[] = [
  {
    name: "landing-portal", path: "/", as: "signed-out", fullPage: false,
    prepare: async page => {
      await page.locator("[data-portal]").evaluate(portal => portal.scrollIntoView());
    },
  },
  {
    name: "landing-hero", path: "/", as: "signed-out", fullPage: false,
    prepare: async page => {
      await page.locator("[data-portal]").evaluate(portal => portal.scrollIntoView({ block: "end" }));
      await page.locator("[data-duet] img").evaluate((image: HTMLImageElement) => image.decode());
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
