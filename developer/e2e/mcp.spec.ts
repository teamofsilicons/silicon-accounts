import { expect, test } from "@playwright/test";
import { mock } from "./fixtures";

test("an MCP alone can satisfy the distribution step", async ({page}) => {
  const changes = await mock(page, true);
  await page.goto("/apps/test-app/publishing?step=3");
  const field = page.getByLabel("MCP server URL");
  await field.fill("https://example.org/mcp?token=private");
  await page.getByRole("button",{name:"Connect MCP"}).click();
  await expect(page.getByText(/without credentials/)).toBeVisible();
  expect(changes.filter(c => c.path.endsWith("/mcp"))).toHaveLength(0);
  await field.fill("https://example.org/mcp");
  await page.getByLabel(/requires OAuth/).check();
  await page.getByRole("button",{name:"Connect MCP"}).click();
  await expect(page.getByText("MCP configured")).toBeVisible();
  expect(changes.find(c => c.path.endsWith("/mcp"))?.body).toEqual({endpoint:{url:"https://example.org/mcp",oauth:true}});
  await expect(page.getByText("silicon-apps mcp-auth test-app login")).toBeVisible();
  await page.getByRole("button",{name:/7 Review and publish/}).click();
  await expect(page.getByRole("button",{name:"Publish app"})).toBeEnabled();
  await expect(page.getByText("No release packages yet")).toHaveCount(0);
});

test("a published app can ask for another review without selecting its own level",async ({page})=>{
  const changes=await mock(page,true,{published:true,silicon_friendly_level:3});
  await page.goto("/apps/test-app/publishing?step=7");
  await expect(page.getByText(/even without a badge/)).toBeVisible();
  await page.getByText("How the three levels work").click();
  await expect(page.locator("details strong").filter({ hasText: /^L\d · / })).toHaveText([
    "L1 · Discoverable", "L2 · Scriptable", "L3 · Silicon sign-in",
  ]);
  await page.getByRole("button",{name:"Request a Silicon Friendly review"}).click();
  await expect(page.getByText("Review requested")).toBeVisible();
  expect(changes.filter(c=>c.path.endsWith("/friendliness")).map(c=>c.body)).toEqual([{}]);
  await page.reload();
  await expect(page.getByText("Review requested")).toBeVisible();
  await expect(page.getByText("L3",{exact:true})).toBeVisible();
});
