import { cookies } from "next/headers";
import { AudiencePage } from "@/components/marketing/audience-page";
import { stories } from "@/components/marketing/stories";
import { pageMetadata } from "@/lib/seo";
import { developerUrl } from "@/lib/server/meta";
import { hasSessionCookie } from "@/lib/server/session";

const story = stories.enterprise;
export const metadata = pageMetadata({ title: story.title, description: story.intro, path: "/enterprise" });

export default async function Page() {
  return <AudiencePage audience="enterprise" signedIn={hasSessionCookie(await cookies())} developerUrl={await developerUrl()} />;
}
