import { InterfaceLab } from "@/components/kitchen/interface/interface-lab";

export const metadata = { title: "Interface consent lab", robots: { index: false, follow: false } };

export default async function Page({ searchParams }: { searchParams: Promise<Record<string, string | string[] | undefined>> }) {
  const query = await searchParams;
  const state = new URLSearchParams(typeof query.state === "string" ? query.state : "");
  const read = (name: string) => typeof query[name] === "string" ? query[name] : state.get(name) ?? "";
  // Every switch link carries the full list. Bound its size in public preview URLs.
  const list = query.people === undefined && !state.has("people") ? "anil,saket" : read("people");
  const handles = [...new Set([read("add").toLowerCase(), ...list.split(",")].filter(value => /^[a-z][a-z0-9_]{0,23}$/.test(value)))].slice(0, 16);
  return <InterfaceLab handles={handles} view={read("view")} initialLayout={read("layout")} initialSample={read("sample")} />;
}
