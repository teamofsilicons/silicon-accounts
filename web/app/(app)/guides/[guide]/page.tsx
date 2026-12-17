import { cookies, headers } from "next/headers";
import { notFound } from "next/navigation";
import Link from "next/link";
import { ArrowLeft } from "lucide-react";
import { ButtonLink } from "@/components/foundation/button-link";
import { topics } from "@/components/guides/topics";
import { Foot, More, TopBar } from "@/components/marketing/parts";
import styles from "@/components/guides/guides.module.css";
import shared from "@/components/marketing/marketing.module.css";
import { AUDIENCES, audiences, findTopic, topicPath } from "@/lib/audiences";
import { JsonLd, pageMetadata } from "@/lib/seo";
import { developerUrl } from "@/lib/server/meta";
import { hasSessionCookie } from "@/lib/server/session";
import { CANONICAL_ORIGIN, SITE_NAME } from "@/lib/site";

export async function generateMetadata({ params }: PageProps<"/guides/[guide]">) {
  const slug = findTopic((await params).guide);
  if (!slug) return {};
  const guide = topics[slug];
  return pageMetadata({ title: guide.title, description: guide.summary, path: topicPath(slug), type: "article" });
}

export default async function Page({ params }: PageProps<"/guides/[guide]">) {
  const slug = findTopic((await params).guide);
  if (!slug) notFound();
  const current = audiences.find(key => AUDIENCES[key].guides.some(value => value === slug))!;
  const audience = AUDIENCES[current];
  const guide = topics[slug];
  const signedIn = hasSessionCookie(await cookies());
  const backLabel = current === "home" ? (signedIn ? "Your account" : SITE_NAME) : `${audience.label} guides`;
  const portal = await developerUrl();
  const [label, href] = guide.action;
  const next = audience.guides[(audience.guides.findIndex(item => item === slug) + 1) % audience.guides.length]!;
  return (
    <div className={shared.page}>
      <a className="skip-link" href="#main">Skip to content</a>
      <TopBar signedIn={signedIn} developerUrl={portal} current="guides" />
      <main id="main" className={styles.main} tabIndex={-1}>
        <article className={styles.article}>
          <header className={styles.head}>
            <Link className={styles.docJump} href={current === "home" ? audience.path : `${audience.path}#guides`}>
              <ArrowLeft size={16} aria-hidden /> {backLabel}
            </Link>
            <h1 className={shared.h1}>{guide.title}</h1>
            <p className={shared.heroLede}>{guide.summary}</p>
          </header>
          <ol className={styles.steps}>
            {guide.steps.map(({ title, body, command }, index) => (
              <li key={title} className={styles.step}>
                <span className={styles.number} data-sq="surface" aria-hidden>{index + 1}</span>
                <div className={styles.stepBody}>
                  <h2 className={styles.stepTitle}>{title}</h2>
                  <p className={styles.para}>{body}</p>
                  {command && <pre className={styles.command} tabIndex={0}><code>{command}</code></pre>}
                </div>
              </li>
            ))}
          </ol>
          <div className={shared.duoCopy}>
            <ButtonLink size="lg" external={href.startsWith("https:")} href={href}>{label}</ButtonLink>
            {guide.reference && <More external href={`${portal}/docs/accounts/start/${guide.reference[1]}`}>{guide.reference[0]}</More>}
            <More href={topicPath(next)}>Next guide · {topics[next].title}</More>
          </div>
        </article>
      </main>
      <Foot developerUrl={portal} note="The names, handles and app IDs in these guides are examples."/>
      <JsonLd nonce={(await headers()).get("x-nonce") ?? undefined} graph={[{
        "@type": "HowTo",
        url: CANONICAL_ORIGIN + topicPath(slug),
        name: guide.title,
        description: guide.summary,
        step: guide.steps.map(({ title, body, command }, index) => ({
          "@type": "HowToStep", position: index + 1, name: title, text: [body, command].filter(Boolean).join("\n"),
        })),
      }]}/>
    </div>
  );
}
