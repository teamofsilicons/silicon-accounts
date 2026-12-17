import Link from "next/link";
import Image from "next/image";
import { ArrowRight, ArrowUpRight, BriefcaseBusiness, Check, CircleCheck, Building2, UserRound, Bot, Cloud, KeyRound } from "lucide-react";
import { ButtonLink } from "@/components/foundation/button-link";
import { topics } from "@/components/guides/topics";
import { AUDIENCES, topicPath, type Audience } from "@/lib/audiences";
import { paths } from "@/lib/navigation";
import { Actions, Foot, FrameChrome, GITHUB, GitHubMark, More, ORGANIZATIONS_URL, SectionHead, Terminal, TopBar, Vignette } from "./parts";
import { stories } from "./stories";
import shared from "./marketing.module.css";
import styles from "./audience.module.css";

const examples = "Alex, Scout, Studio and Briefcase are examples.";

function Pass({ name, work }: { name: "Alex" | "Scout" | "Atlas"; work: boolean }) {
  const agent = name !== "Alex";
  const closed = work && !agent;
  return (
    <div className={styles.pass}>
      <div className={styles.passHead}>
        {agent ? <Bot size={16} /> : <UserRound size={16} />}
        {agent ? "Silicon" : "Carbon"}
        <span className={styles.serial} aria-hidden />
      </div>
      <div className={styles.person}>
        <Image className={styles.portrait} unoptimized src={`/${name.toLowerCase()}.png`} width={54} height={54} alt="" />
        <div>
          <strong>{name}</strong>
          <code>{agent ? "si:" : "c:"}{name.toLowerCase()}{work && ".studio"}</code>
        </div>
      </div>
      <div className={styles.passFoot}>
        {work ? <Building2 size={15} /> : <BriefcaseBusiness size={15} />}
        {work ? "Studio" : "Briefcase"}
        <span data-closed={closed}><i />{work ? (closed ? "Closed" : "Active") : "Signed in"}</span>
      </div>
    </div>
  );
}

function Example({ audience }: { audience: Audience }) {
  if (audience === "poweruser") return (
    <Terminal label="Review Scout’s app access as its custodian" title="Custodian · CLI" lines={[
      { text: "$ silicon-accounts silicon apps list si:scout" },
      { text: "$ silicon-accounts silicon signins si:scout" },
      { kind: "gap" },
      { text: "# Allow new tokens only for Briefcase", kind: "quiet" },
      { text: "$ silicon-accounts silicon apps allow si:scout briefcase" },
    ]} />
  );
  const company = audience === "enterprise";
  const rows = company
    ? [["Studio", "Selected apps only"], ["Design team", "Briefcase allowed"], ["Alex", "Briefcase excluded"]]
    : [["Basic profile", "Always shared"], ["Email address", "Required"], ["Time zone", "Optional"]];
  return (
    <Vignette className={styles.sheet}>
      <FrameChrome title={company ? "Studio · App access" : "Sign in to Briefcase"} />
      <div className={styles.request}>
        <BriefcaseBusiness size={27}/>
        <strong>{company ? "Can Alex use Briefcase?" : "Briefcase wants to see"}</strong>
        {rows.map(([label, status], i) => (
          <div key={label}>
            {!company && <span>{i < 2 && <Check size={14}/>}</span>}
            {label}<small>{status}</small>
          </div>
        ))}
        <p>{company ? "Access denied for c:alex.studio" : "Continue as c:alex"}</p>
      </div>
    </Vignette>
  );
}

export function AudiencePage({ audience, signedIn, developerUrl }: { audience: Audience; signedIn: boolean; developerUrl: string }) {
  const story = stories[audience];
  const company = audience === "enterprise";
  const power = audience === "poweruser";
  const portal = `${developerUrl}/docs/accounts`;
  const Spotlight = company ? Building2 : power ? Cloud : KeyRound;
  return (
    <div className={shared.page}>
      <a className="skip-link" href="#main">Skip to content</a>
      <TopBar signedIn={signedIn} developerUrl={developerUrl} current={audience} />
      <main id="main" className={shared.main} tabIndex={-1}>
        <section className={styles.hero} aria-labelledby="headline">
          <div className={styles.copy}>
            {audience === "home" ? (
              <a href={GITHUB} className={styles.tag}><GitHubMark /> Open source on GitHub <ArrowUpRight size={13} /></a>
            ) : <p className={styles.tag}>{company ? <Building2 size={16}/> : <Bot size={16}/>} {AUDIENCES[audience].label}</p>}
            <h1 id="headline" className={shared.h1}>{story.title}</h1>
            <p className={shared.heroLede}>{story.intro}</p>
            {audience === "home" ? <Actions signedIn={false}/> : (
              <div className={shared.actions}>
                <ButtonLink size="lg" href={company ? ORGANIZATIONS_URL : paths.silicons} external={company}>
                  {company ? "Open Organizations" : "Open Silicons"} {company ? <ArrowUpRight size={16}/> : <ArrowRight size={16}/>}
                </ButtonLink>
                <ButtonLink size="lg" variant="secondary" href="#guides">Read guides</ButtonLink>
              </div>
            )}
          </div>
          <div className={styles.scene} role="group" aria-label={company ? "Studio after Alex leaves" : "Two accounts in Briefcase"}>
            <Pass name={power ? "Atlas" : "Alex"} work={company}/>
            <Pass name="Scout" work={company}/>
          </div>
        </section>

        <section className={shared.band} aria-labelledby="overview">
          <div className={shared.container}>
            <div className={shared.duo}>
              <div className={shared.duoCopy}>
                <SectionHead id="overview" eyebrow={story.eyebrow} title={story.section} />
                {story.points.map(([title, detail]) => (
                  <div key={title} className={styles.point}>
                    <CircleCheck size={18} aria-hidden/>
                    <h3 className={shared.pointTitle}>{title}</h3>
                    <p className={shared.pointBody}>{detail}</p>
                  </div>
                ))}
              </div>
              <div className={styles.stage}>
                <Example audience={audience} />
                {power && (
                  <div className={styles.cliNote}>
                    <p className={shared.pointBody}>Use the custodian CLI to review sign-ins. An allow-list limits new tokens. Remove existing access separately.</p>
                    <More href={topicPath("agent-access")}>Manage Scout’s access</More>
                  </div>
                )}
              </div>
            </div>
          </div>
        </section>

        <section className={styles.spotlight} aria-labelledby="spotlight">
          <div className={shared.container}>
            <Spotlight size={30} aria-hidden/>
            {power ? <>
              <SectionHead id="spotlight" eyebrow="CI and cloud" title="Let a job sign in as Scout" lede="Trust a specific GitHub Actions repository and branch for Scout. The job can then sign in without storing Scout’s STK and request a short-lived identity token for an AWS role."/>
              <More external href={`${portal}/start/ci-and-cloud`}>Set up CI and cloud access</More>
            </> : company ? <>
              <SectionHead id="spotlight" eyebrow="Privacy" title="Work history stays at work" lede="Alex can link a work account to a personal account for sign-in. Studio sees activity for c:alex.studio. It can’t inspect Alex’s linked personal account or activity at another company."/>
              <More href={topicPath("work-accounts")}>How linked sign-in works</More>
            </> : <>
              <SectionHead id="spotlight" eyebrow="Personal and work" title="One sign-in, two separate accounts" lede="Choose c:alex for your own projects or c:alex.studio for work. Linking the two keeps their apps and history separate. Studio can only see activity on the work account."/>
              <More href={topicPath("work-accounts")}>Choose an account when you sign in</More>
            </>}
          </div>
        </section>

        <section className={shared.band} aria-labelledby="guides">
          <div className={shared.container}>
            <SectionHead id="guides" eyebrow="How-to guides" title={story.guides}/>
            <div className={styles.list}>
              {AUDIENCES[audience].guides.map(slug => {
                const { title, summary, icon: Icon } = topics[slug];
                return (
                  <Link href={topicPath(slug)} key={slug}>
                    <Icon size={22} aria-hidden />
                    <div><h3 className={shared.h3}>{title}</h3><p className={shared.pointBody}>{summary}</p></div>
                    <ArrowRight size={19} aria-hidden />
                  </Link>
                );
              })}
            </div>
          </div>
        </section>
        <div className={styles.handoff}>
          <div className={shared.container}>
            {!power && <More href="/poweruser">Run your own AI agents</More>}
            {!company && <More href="/enterprise">Manage a company</More>}
            <More external href={portal}>Build with Silicon Accounts</More>
          </div>
        </div>
      </main>
      <Foot developerUrl={developerUrl} note={examples}/>
    </div>
  );
}
