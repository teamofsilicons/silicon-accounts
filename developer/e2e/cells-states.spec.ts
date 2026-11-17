import {test,expect,type Page} from "@playwright/test";
import {mock} from "./fixtures";

const cell={uuid:"12345678-1234-1234-1234-123456789abc",cell_id:"notes",name:"Notes",status:"active",url:"https://notes.cells.example",created_at:"2026-10-28T12:00:00Z",deleted_at:null,settings:{allowed_origins:[] as string[],redirect_urls:[] as string[]}};
async function cells(page:Page,answer:(path:string,method:string,body:unknown)=>unknown){
  await page.route("**/api/cells/**",async route=>{
    const request=route.request(),path=new URL(request.url()).pathname.replace("/api/cells","");
    const result=answer(path,request.method(),request.postDataJSON());
    if(result instanceof Response)return route.fulfill({status:result.status,json:await result.json()});
    if(result===undefined)throw new Error(`Unexpected Cells request ${request.method()} ${path}`);
    await route.fulfill({json:result});
  });
}

test("saved settings stay confirmed after the cell reloads with them",async({page})=>{
  const errors:string[]=[];page.on("pageerror",error=>errors.push(error.message));await mock(page,true);
  let settings=cell.settings;
  await cells(page,(path,method,body)=>{
    if(path==="/cells/notes")return {cell:{...cell,settings}};
    if(path==="/cells/notes/settings"&&method==="PUT"){settings=body as typeof settings;return {cell:{...cell,settings}};}
    if(path==="/cells/notes/keys")return {keys:[]};
    if(path==="/cells/notes/secrets")return {secrets:[]};
  });
  await page.goto("/cells/notes/settings");
  await page.getByLabel("Allowed web origins").fill("https://my-app.example");
  await page.getByRole("button",{name:"Save settings"}).click();
  await expect(page.getByRole("status").filter({hasText:"Settings saved."})).toBeVisible();
  await expect(page.getByLabel("Allowed web origins")).toHaveValue("https://my-app.example");
  await page.waitForTimeout(500);
  await expect(page.getByRole("status").filter({hasText:"Settings saved."})).toBeVisible();
  expect(errors).toEqual([]);
});

test("a failed cell list shows only the error, and local validation keeps its own words",async({page})=>{
  const errors:string[]=[];page.on("pageerror",error=>errors.push(error.message));await mock(page,true);
  await cells(page,path=>{
    if(path==="/cells")return Response.json({error:{code:"cells_unavailable",message:"Cells is unavailable.",hint:"Try again."}},{status:503});
    if(path==="/invitations")return {invitations:[]};
    if(path==="/cells/notes")return {cell};
    if(path==="/cells/notes/realtime/channels")return {channels:[]};
    if(path.startsWith("/cells/notes/realtime/connections"))return {connections:[]};
  });
  await page.goto("/cells");
  await expect(page.getByText("Cells is unavailable.")).toBeVisible();
  await expect(page.getByText("No cells yet")).toHaveCount(0);
  await page.goto("/cells/notes/realtime");
  await page.getByRole("button",{name:"Create channel"}).click();
  await page.getByLabel("Channel name").fill("..");
  await page.getByRole("button",{name:"Save channel"}).click();
  await expect(page.getByText("Dot and parent channel names are reserved.")).toBeVisible();
  await expect(page.getByText("Something in this page failed")).toHaveCount(0);
  expect(errors).toEqual([]);
});
