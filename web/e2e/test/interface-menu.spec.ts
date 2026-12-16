import { expect, test } from "@playwright/test";

for (const width of [390, 1440]) {
  test.describe(`Consent preview at ${width}px`, () => {
    test.use({ javaScriptEnabled: false, viewport: { width, height: 844 }, colorScheme: width === 390 ? "dark" : "light" });

    test("old Row links stack the sign-in details and lists without an app logo", async ({ page }) => {
      await page.goto(new URL("/__interface?layout=Row&sample=Interface", process.env.INTERFACE_LAB_URL ?? "http://127.0.0.1:8596").href);
      await expect(page.getByRole("button", { name: "Column", exact: true })).toHaveAttribute("aria-pressed", "true");
      const card = page.getByRole("article");
      const title = card.getByRole("heading", { name: "Sign in to Beetle" });
      await expect(title).toBeVisible();
      expect(await title.evaluate(el => el.previousElementSibling === null)).toBe(true);
      const account = card.getByRole("group", { name: "Account", exact: true });
      const blocks = [
        title,
        account.getByText("Account", { exact: true }),
        account.getByRole("button", { name: "Accounts, signed in as Anil" }),
        card.getByRole("list", { name: "Permissions" }),
        card.getByRole("list", { name: "Apps" }),
      ];
      const boxes = await Promise.all(blocks.map(block => block.boundingBox()));
      expect(boxes[1]!.y - boxes[0]!.y - boxes[0]!.height).toBeCloseTo(24);
      expect((await card.boundingBox())!.width).toBe(Math.min(width - 16, 448));
      await expect(card.getByText("Preview", { exact: true })).toHaveCount(0);
      for (let i = 1; i < boxes.length; i++) {
        const prev = boxes[i - 1]!;
        expect(boxes[i]!.x).toBeCloseTo(prev.x);
        expect(boxes[i]!.y).toBeGreaterThanOrEqual(prev.y + prev.height);
      }
      for (const name of ["Permissions", "Apps"]) {
        const heading = card.getByRole("heading", { name, level: 2, exact: true });
        const header = await heading.locator("..").boundingBox();
        const list = await card.getByRole("list", { name, exact: true }).boundingBox();
        expect(list!.y - header!.y - header!.height).toBeCloseTo(8);
        await expect(heading).toHaveCSS("font-size", "16px");
        await expect(heading).toHaveCSS("font-weight", "500");
      }
      const picker = boxes[2]!;
      const rows = await card.getByRole("checkbox").evaluateAll(checks => checks.map(check => {
        const row = check.closest("li")!;
        const label = row.querySelector("label")!.getBoundingClientRect();
        const square = check.firstElementChild!.getBoundingClientRect();
        return { left: label.left, right: square.right, height: row.getBoundingClientRect().height };
      }));
      expect(rows).toHaveLength(9);
      for (const row of rows) {
        expect(row.left).toBeCloseTo(picker.x);
        expect(row.right).toBeCloseTo(picker.x + picker.width);
        expect(row.height).toBe(32);
      }
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    });

    test("only selects and adds demo accounts using HTML", async ({ page }) => {
      await page.goto(new URL("/__interface", process.env.INTERFACE_LAB_URL ?? "http://127.0.0.1:8596").href);
      const open = async (name: string) => {
        await page.getByRole("button", { name: "Accounts, signed in as " + name }).click();
        const dialog = page.getByRole("dialog", { name: /Accounts, signed in/ });
        await expect(dialog).toBeInViewport({ ratio: 0.99 });
        // The native popover can be fully in view while its links are still moving.
        await dialog.evaluate(async el => {
          await Promise.all(el.getAnimations().map(animation => animation.finished));
        });
      };
      await open("Anil");
      const trigger = await page.getByRole("button", { name: "Accounts, signed in as Anil" }).boundingBox();
      const menu = await page.getByRole("dialog", { name: /Accounts, signed in/ }).boundingBox();
      expect(menu!.y).toBeGreaterThanOrEqual(trigger!.y + trigger!.height);
      await page.getByRole("link", { name: "Saket c:saket" }).click();
      await open("Saket");
      await page.getByRole("link", { name: "Add another account" }).click();
      await page.getByLabel("Demo account ID").fill("maya");
      await page.getByRole("button", { name: "Continue" }).click();
      await open("Maya");
      await expect(page.getByText(/^(Your accounts|Sign out)$/)).toHaveCount(0);
      await expect(page.getByRole("link", { name: "Add another account" })).toBeVisible();
    });
  });

  test(`at ${width}px both actions wait for the end of the request and stay in place`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    await page.goto(new URL("/__interface?layout=Column&sample=Interface", process.env.INTERFACE_LAB_URL ?? "http://127.0.0.1:8596").href);
    const card = page.getByRole("article");
    const body = card.getByRole("region", { name: "Sign-in details" });
    const header = card.locator(":scope > header");
    const proceed = card.getByRole("button", { name: "Continue", exact: true });
    const deny = card.getByRole("button", { name: "Deny", exact: true });
    const positions = () => Promise.all([header, proceed, deny].map(part => part.boundingBox()));
    await expect(card).toBeInViewport({ ratio: 0.99 });
    await expect(body).toBeVisible();
    await page.evaluate(() => document.fonts.ready);
    const before = await positions();
    expect(before[2]!.x + before[2]!.width).toBeLessThan(before[1]!.x);
    await expect(proceed).toBeDisabled();
    await expect(deny).toBeDisabled();
    await body.evaluate(el => { el.scrollTop = (el.scrollHeight - el.clientHeight) / 2; });
    await expect.poll(() => body.evaluate(el => el.scrollTop)).toBeGreaterThan(0);
    await expect(proceed).toBeDisabled();
    await expect(deny).toBeDisabled();
    await body.press("End");
    await expect(proceed).toBeEnabled();
    await expect(deny).toBeEnabled();
    await expect(body.getByRole("checkbox", { name: "Write", exact: true })).toBeInViewport({ ratio: 0.99 });
    const note = card.getByText("You can revoke access in Silicon Accounts.");
    expect((await note.boundingBox())!.y).toBeGreaterThan(before[1]!.y + before[1]!.height);
    expect(await positions()).toEqual(before);
    await body.press("Home");
    await expect.poll(() => body.evaluate(el => el.scrollTop)).toBe(0);
    await expect(proceed).toBeEnabled();
    await expect(deny).toBeEnabled();
    await deny.click();
    await expect(card.getByRole("heading", { name: "Access denied" })).toBeVisible();
    await card.getByRole("button", { name: "Back to preview" }).click();
    await expect(proceed).toBeDisabled();
    await expect(deny).toBeDisabled();
  });

  test(`at ${width}px expanding a permission leaves its chevron under the pointer`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    const url = new URL("/__interface?layout=Column&sample=Interface", process.env.INTERFACE_LAB_URL ?? "http://127.0.0.1:8596");
    const body = page.getByRole("region", { name: "Sign-in details" });
    const toggle = async (name: string) => {
      const trigger = body.getByRole("button", { name: `${name} details` });
      const fields = body.getByRole("list", { name: `${name} details` });
      const box = (await trigger.boundingBox())!;
      const scroll = await body.evaluate(el => el.scrollTop);
      const click = () => page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
      await click();
      await expect(fields).toBeVisible();
      expect(await body.evaluate(el => el.scrollTop)).toBe(scroll);
      expect((await fields.boundingBox())!.y).toBeGreaterThan(box.y + box.height);
      await click();
      await expect(fields).toBeHidden();
      expect(await body.evaluate(el => el.scrollTop)).toBe(scroll);
    };
    await page.goto(url.href);
    await body.press("End");
    await expect(page.getByRole("button", { name: "Continue", exact: true })).toBeEnabled();
    await toggle("Briefcase");
    await toggle("Write");
    url.searchParams.set("sample", "App");
    await page.goto(url.href);
    await expect(page.getByRole("button", { name: "Continue", exact: true })).toBeEnabled();
    await toggle("Profile");
  });
}

test("each list shows its description directly below the heading", async ({ page }) => {
  await page.goto(new URL("/__interface?layout=Column&sample=Interface", process.env.INTERFACE_LAB_URL ?? "http://127.0.0.1:8596").href);
  for (const [name, text] of [
    ["Permissions", "Choose what Beetle can see and do."],
    ["Apps", "Choose which apps Beetle can connect to."],
  ]) {
    const heading = page.getByRole("heading", { name, level: 2, exact: true });
    const description = page.getByText(text, { exact: true });
    await expect(description).toBeVisible();
    await expect(page.getByRole("button", { name: `About ${name}` })).toHaveCount(0);
    const title = (await heading.boundingBox())!;
    const note = (await description.boundingBox())!;
    expect(note.x).toBeCloseTo(title.x);
    expect(note.y - title.y - title.height).toBeCloseTo(4);
  }
});

test("permission marks span the full checkbox, including its border", async ({ page }) => {
  await page.goto(new URL("/__interface?layout=Column&sample=Interface", process.env.INTERFACE_LAB_URL ?? "http://127.0.0.1:8596").href);
  for (const name of ["Profile", "Name and ID"]) {
    const mark = page.getByRole("checkbox", { name, exact: true }).locator("svg");
    await expect(mark).toBeVisible();
    const sizes = await mark.evaluate(svg => {
      const box = svg.parentElement!.getBoundingClientRect();
      const tick = svg.getBoundingClientRect();
      return { box: [box.x, box.y, box.width, box.height], tick: [tick.x, tick.y, tick.width, tick.height] };
    });
    expect(sizes.tick).toEqual(sizes.box);
  }
});

test("Column explains both lists and lets people manage apps without leaving the card", async ({ page }) => {
  await page.goto(new URL("/__interface?layout=Column&sample=Interface", process.env.INTERFACE_LAB_URL ?? "http://127.0.0.1:8596").href);
  const list = page.getByRole("list", { name: "Apps", exact: true });
  const app = (name: string) => list.getByRole("checkbox", { name, exact: true });
  const profile = page.getByRole("checkbox", { name: "Profile", exact: true });
  const names = ["DM", "Ring", "Stream", "Briefcase", "Write"];
  await expect(page.getByRole("list", { name: "Permissions" })).toHaveAccessibleDescription("Choose what Beetle can see and do.");
  await expect(list).toHaveAccessibleDescription("Choose which apps Beetle can connect to.");
  await expect(page.getByRole("button", { name: "Manage access" })).toHaveCount(0);
  await expect(page.getByText(/Beetle can send messages/)).toHaveCount(0);
  await expect(list.getByRole("listitem")).toHaveText(names);
  await expect(list.getByRole("checkbox", { checked: true })).toHaveCount(names.length);
  const target = await profile.boundingBox();
  expect(target!.height).toBe(32);
  for (const name of names) {
    const box = await app(name).boundingBox();
    expect(box).toMatchObject({ x: target!.x, width: target!.width, height: target!.height });
  }
  expect((await list.boundingBox())!.height).toBeCloseTo(target!.height * names.length);
  const card = page.getByRole("article");
  const height = (await card.boundingBox())!.height;
  const details = list.getByRole("button", { name: "DM details" });
  const fields = list.getByRole("list", { name: "DM details" });
  const actions = page.getByRole("button", { name: "Continue", exact: true });
  const actionPosition = await actions.boundingBox();
  await expect(list.getByRole("button", { name: "Stream details" })).toHaveCount(0);
  await expect(details).toHaveAttribute("aria-expanded", "false");
  await details.click();
  await expect(details).toHaveAttribute("aria-expanded", "true");
  await expect(fields).toBeVisible();
  await expect(page.getByRole("dialog", { name: "DM details" })).toHaveCount(0);
  await expect(fields.getByRole("checkbox", { name: "Share time zone" })).not.toBeChecked();
  const email = fields.getByRole("checkbox", { name: "Share email" });
  const parent = await app("DM").boundingBox();
  const child = await email.boundingBox();
  expect(child).toMatchObject({ x: parent!.x, width: parent!.width, height: parent!.height });
  expect(child!.y).toBeCloseTo(parent!.y + parent!.height);
  const textStart = (label: Element) => {
    const range = document.createRange();
    range.selectNodeContents(label.lastChild!);
    return range.getBoundingClientRect().left;
  };
  const nameStart = await list.getByText("DM", { exact: true }).evaluate(textStart);
  const emailLabel = fields.getByText("Share email");
  await expect(fields.locator('label > svg[aria-hidden="true"]')).toHaveCount(2);
  expect(await emailLabel.evaluate(textStart)).toBeCloseTo(nameStart);
  await expect(fields).toHaveCSS("border-inline-start-width", "0px");
  await expect(emailLabel).toHaveCSS("color", await list.getByText("DM", { exact: true }).evaluate(el => getComputedStyle(el).color));
  await email.click();
  await expect(email).toBeChecked();
  await expect(app("DM")).toBeChecked();
  expect((await card.boundingBox())!.height).toEqual(height);
  expect(await actions.boundingBox()).toEqual(actionPosition);
  await page.keyboard.press("Escape");
  await expect(details).toBeFocused();
  await expect(fields).toBeHidden();
  await details.click();
  await expect(email).toBeChecked();
  await list.getByText("DM", { exact: true }).click();
  await expect(app("DM")).not.toBeChecked();
  await expect(details).toHaveCount(0);
  await app("DM").click();
  await details.click();
  await expect(email).not.toBeChecked();
  await details.click();
  const write = list.getByRole("button", { name: "Write details" });
  await write.click();
  const shareEmail = list.getByRole("list", { name: "Write details" }).getByRole("checkbox", { name: "Share email" });
  await shareEmail.focus();
  await expect(shareEmail).toBeInViewport({ ratio: 0.99 });
  await write.click();
  for (const name of names) await app(name).click();
  await expect(list.getByRole("checkbox", { checked: true })).toHaveCount(0);
  await expect(page.getByText(/No apps selected/)).toHaveCount(0);
  await expect(list.getByRole("listitem")).toHaveText(names);
  expect((await card.boundingBox())!.height).toEqual(height);
  await expect(profile).toBeChecked();
  await app("Ring").click();
  await page.getByRole("region", { name: "Sign-in details" }).press("End");
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Beetle would connect to 1 app", exact: true })).toBeVisible();
});

test("Column uses the request name and describes required-only sign-in accurately", async ({ page }) => {
  for (const [sample, note] of [
    ["App", "Choose what Silicon Write can see and do."],
    ["Sign-in only", "Silicon DM needs your name and ID to sign you in."],
  ]) {
    const url = new URL("/__interface?layout=Column", process.env.INTERFACE_LAB_URL ?? "http://127.0.0.1:8596");
    url.searchParams.set("sample", sample);
    await page.goto(url.href);
    await expect(page.getByText(note, { exact: true })).toBeVisible();
    await expect(page.getByRole("list", { name: "Permissions" })).toHaveAccessibleDescription(note);
    await expect(page.getByRole("heading", { name: "Apps", exact: true })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Continue", exact: true })).toBeEnabled();
    await expect(page.getByRole("button", { name: "Deny", exact: true })).toBeEnabled();
  }
});

test("Profile expands independently of sharing and reflects individual choices", async ({ page }) => {
  await page.goto(new URL("/__interface?layout=Column&sample=Interface", process.env.INTERFACE_LAB_URL ?? "http://127.0.0.1:8596").href);
  const permissions = page.getByRole("list", { name: "Permissions" });
  const checks = permissions.getByRole("checkbox");
  await expect(checks).toHaveCount(4);
  await expect(checks.last()).toHaveAccessibleName("Name and ID");
  await expect(checks.last()).toBeDisabled();
  await expect(checks.last()).toBeChecked();
  await expect(page.getByRole("heading", { name: /^(Optional|Required to Sign In)$/i })).toHaveCount(0);
  const details = permissions.getByRole("button", { name: "Profile details" });
  const box = (name: string) => page.getByRole("checkbox", { name, exact: true });
  await expect(box("Phone number")).toBeHidden();
  const heading = (name: string) => page.getByRole("heading", { level: 2, name, exact: true });
  await expect(heading("Permissions")).toHaveCSS("font-size", await heading("Apps").evaluate(el => getComputedStyle(el).fontSize));
  const label = page.locator("label").filter({ hasText: /^Profile$/ });
  const trigger = await details.boundingBox();
  const parent = await box("Profile").boundingBox();
  expect(trigger!.x).toBeGreaterThan((await label.boundingBox())!.x);
  expect(parent!.x - trigger!.x - trigger!.width).toBeGreaterThanOrEqual(0);
  expect(parent!.x - trigger!.x - trigger!.width).toBeLessThan(trigger!.width);
  await label.click();
  await expect(box("Profile")).not.toBeChecked();
  await expect(details).toHaveAttribute("aria-expanded", "false");
  await label.click();
  const card = page.getByRole("article");
  const actions = page.getByRole("button", { name: "Continue", exact: true });
  const cardBefore = await card.boundingBox();
  const actionsBefore = await actions.boundingBox();
  await details.click();
  const fields = permissions.getByRole("list", { name: "Profile details" });
  await expect(fields).toBeVisible();
  await expect(fields.locator('label > svg[aria-hidden="true"]')).toHaveCount(4);
  expect((await box("Phone number").boundingBox())!.x).toBeCloseTo(parent!.x);
  await expect(box("Phone number")).toBeChecked();
  await expect(fields.getByRole("checkbox")).toHaveCount(4);
  await expect(fields.getByText("Phone number")).toHaveCSS("font-size", await label.evaluate(el => getComputedStyle(el).fontSize));
  expect(await card.boundingBox()).toEqual(cardBefore);
  expect(await actions.boundingBox()).toEqual(actionsBefore);
  await box("Phone number").click();
  await expect(box("Profile")).toHaveAttribute("aria-checked", "mixed");
  await page.keyboard.press("Escape");
  await expect(fields).toBeHidden();
  await expect(details).toBeFocused();
  expect(await card.boundingBox()).toEqual(cardBefore);
  await details.click();
  await expect(box("Phone number")).not.toBeChecked();
  await details.click();
  await expect(fields).toBeHidden();
  await box("Profile").click();
  await details.click();
  await expect(box("Phone number")).toBeChecked();
  await expect(box("Name and ID")).toBeDisabled();
  await box("Profile").click();
  await expect(fields).toBeVisible();
  await expect(fields.getByRole("checkbox", { checked: true })).toHaveCount(0);
  await box("Phone number").click();
  await expect(box("Profile")).toHaveAttribute("aria-checked", "mixed");
});
