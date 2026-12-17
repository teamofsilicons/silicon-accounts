import type { ScreenSpec } from "../../scripts/screens-types";

export const screens: ScreenSpec[] = [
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
