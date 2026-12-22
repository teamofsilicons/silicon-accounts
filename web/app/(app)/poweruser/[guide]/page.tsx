import { notFound, permanentRedirect } from "next/navigation";
import { GUIDE_SLUGS, legacyDestination } from "@/lib/public-pages";
import { developerUrl } from "@/lib/server/meta";

export default async function Page({ params }: PageProps<"/poweruser/[guide]">) {
  const { guide } = await params;
  const slug = GUIDE_SLUGS.find(value => value === guide);
  if (!slug) notFound();
  permanentRedirect(legacyDestination(slug, await developerUrl()));
}
