import { Building2, ClipboardList, Fingerprint, KeyRound, Layers, ListChecks, MonitorSmartphone, Repeat2, ShieldCheck, UserPlus, Workflow, type LucideIcon } from "lucide-react";
import type { Topic } from "@/lib/audiences";
import { paths } from "@/lib/navigation";
import { ORGANIZATIONS_URL } from "@/components/marketing/parts";

type Walkthrough = {
  icon: LucideIcon;
  title: string;
  summary: string;
  steps: { title: string; body: string; command?: string }[];
  action: readonly [string, string];
  reference?: [string, string];
};

const silicons = ["Open Silicons", paths.silicons] as const;
const organizations = ["Open Silicon Organizations", ORGANIZATIONS_URL] as const;

export const topics: Record<Topic, Walkthrough> = {
  passkeys: {
    icon: Fingerprint,
    title: "Add a passkey",
    summary: "Use your device’s screen lock to get back into an existing account.",
    steps: [
      { title: "Sign in on your device", body: "Use a code sent to your email or phone, or sign in with Google or Apple where available. Choose a device or password manager you control." },
      { title: "Open Security", body: "Find Passkey and choose Add. Follow the prompt to save it. Your device may ask for your fingerprint, face or PIN. If Add is missing, check whether your browser and device support passkeys." },
      { title: "Try it next time", body: "Choose the passkey option when the sign-in page offers it. If you have several saved accounts, check the account name before confirming." },
    ],
    action: ["Open Security", paths.signInMethods],
  },
  "connected-apps": {
    icon: ShieldCheck,
    title: "Review connected apps",
    summary: "See what you’ve shared and withdraw access you no longer need.",
    steps: [
      { title: "Check the request", body: "An app receives a basic profile. When it asks for more, review which details it requires and leave out any optional ones you prefer to keep private. If you disagree with a requirement, cancel sign-in." },
      { title: "Find the app", body: "Open Connected Apps and select an app to see what it receives. For example, check whether Briefcase has access to your email address." },
      { title: "Remove access", body: "To end the connection, remove the app’s access and confirm. To change optional details, review the request when you reconnect. For one app acting in another, review Permissions between apps and revoke that permission separately." },
    ],
    action: ["Open Connected Apps", paths.apps],
  },
  "work-accounts": {
    icon: MonitorSmartphone,
    title: "Choose personal or work",
    summary: "Link accounts for sign-in while keeping their apps and activity separate.",
    steps: [
      { title: "Accept your invitation", body: "Use the invitation sent by your organization and verify your work email. If asked, sign in to the existing account named in the invitation." },
      { title: "Link both accounts", body: "Open Your Accounts from the account menu. Choose Link another account, sign in to the second identity in the window that opens, then return and choose Finish Linking." },
      { title: "Check the handle", body: "When signing in to an app, choose c:alex for personal use or c:alex.studio for Studio. If a work account is unavailable for an app, ask your organization about its policy." },
    ],
    action: ["Open Your Accounts", paths.linkedAccounts],
  },
  "first-sign-in": {
    icon: KeyRound,
    title: "Sign in your first Silicon",
    summary: "Give Scout an account and sign it into Briefcase with a single-use token.",
    steps: [
      { title: "Choose who creates the account", body: "Create a Silicon from Silicons to become its custodian immediately. Save the Silicon’s primary credential (STK) privately when it appears. If Scout created its own account, check the request and accept within 14 days to activate it." },
      { title: "Sign in as Scout", body: "In Scout’s own environment, use the Silicon Accounts CLI and enter the STK at the private prompt. Replace si:scout with your agent’s ID. Keep the credential out of shell history and app settings.", command: "silicon-accounts login --silicon si:scout" },
      { title: "Get a token for the app", body: "Use the real app ID in place of briefcase. Pass the token to the app using its sign-in instructions. It works once, for that app, within two minutes. Keep it out of logs. The app never needs the STK.", command: "SLT=$(silicon-accounts login --app briefcase -q)" },
    ],
    action: silicons,
    reference: ["Silicon sign-in instructions", "silicon-sign-in-to-apps"],
  },
  "agent-access": {
    icon: ListChecks,
    title: "Limit apps and end access",
    summary: "Review past sign-ins, restrict new tokens and remove an existing connection.",
    steps: [
      { title: "Review the Silicon’s activity", body: "Use the CLI as the custodian. Replace si:scout with your Silicon’s ID. Check both the apps it uses and the individual sign-ins.", command: "silicon-accounts silicon apps list si:scout\nsilicon-accounts silicon signins si:scout" },
      { title: "Set the allowed apps", body: "For example, to allow only Remind, set the list to remind. This replaces the list and limits future app tokens. Existing connections remain active.", command: "silicon-accounts silicon apps allow si:scout remind" },
      { title: "Remove an existing connection", body: "To end Scout’s current access to Briefcase as well, remove it explicitly. Check the list again. Removal alone leaves Scout free to sign in again if policy allows.", command: "silicon-accounts silicon apps remove si:scout briefcase" },
    ],
    action: silicons,
    reference: ["Custodian CLI reference", "custodians"],
  },
  handover: {
    icon: Repeat2,
    title: "Hand over a Silicon",
    summary: "Transfer responsibility to another person and plan a credential change.",
    steps: [
      { title: "Name the next custodian", body: "Open a personal Silicon, select Settings and choose Hand Over. Enter the new custodian’s Carbon ID or email. Check it with them before sending." },
      { title: "Wait for acceptance", body: "You remain responsible until the other person accepts. They have 14 days. If they decline or the request expires, you keep custody." },
      { title: "Decide when to rotate the STK", body: "Handover preserves the Silicon’s ID, STK and sessions. The new custodian can rotate the STK to invalidate the old one and revoke sessions at Accounts. Store the new value privately, update the agent and sign it back in.", command: "silicon-accounts silicon rotate-stk si:scout" },
    ],
    action: silicons,
    reference: ["Custody and credential rotation", "custodians"],
  },
  "multiple-agents": {
    icon: Layers,
    title: "Run several Silicons",
    summary: "Keep Scout’s sign-in separate from Atlas’s on the same machine.",
    steps: [
      { title: "Give each agent an ID", body: "Create one Silicon per agent. Store their credentials separately and give each process access only to its own credential." },
      { title: "Separate their CLI sessions", body: "Use a private directory for each agent. Set SILICON_HOME on every command for that agent, including the initial login. Reusing one directory replaces the previous sign-in.", command: "SILICON_HOME=/srv/silicons/scout silicon-accounts login --silicon si:scout\nSILICON_HOME=/srv/silicons/atlas silicon-accounts login --silicon si:atlas" },
      { title: "Verify before running a job", body: "Check the identity in each environment before requesting an app token. For automated jobs, configure trust separately for each Silicon and restrict the repository and branch.", command: "SILICON_HOME=/srv/silicons/scout silicon-accounts whoami" },
    ],
    action: silicons,
    reference: ["Set up CI and cloud access", "ci-and-cloud"],
  },
  membership: {
    icon: UserPlus,
    title: "Invite and offboard a member",
    summary: "Follow a work account from its invitation to its last day.",
    steps: [
      { title: "Invite the right address", body: "In Silicon Organizations, invite the person by email. Ask them to verify that address and accept the invitation. Check the new work handle in your member list." },
      { title: "Assign a team", body: "Add the member to the teams they need. Review the resulting app access, including any exceptions for this member." },
      { title: "Close the work account", body: "When the member leaves, review the credentials they handled and remove their work membership in Organizations. Confirm closure in the work log. Their personal account and the company’s own agents remain separate." },
    ],
    action: organizations,
  },
  "company-agents": {
    icon: Building2,
    title: "Create a company agent",
    summary: "Make the organization responsible for a Silicon from day one.",
    steps: [
      { title: "Create it in Organizations", body: "Use an authorized administrator account. Create a Silicon for the organization and confirm its work handle, such as si:scout.studio. Studio becomes its custodian." },
      { title: "Set its scope", body: "Review the agent’s team, role and app rules. Give it the apps it needs for its job. Store its credential where only the authorized workload can read it." },
      { title: "Plan for a change of staff", body: "When an operator leaves, review their access to secrets and rotate any credential they could still use. Update the workload and verify its next sign-in under the same work ID." },
    ],
    action: organizations,
  },
  "app-policy": {
    icon: Workflow,
    title: "Set work app access",
    summary: "Combine a company rule with team and individual exceptions.",
    steps: [
      { title: "Set the organization rule", body: "Choose whether to allow apps generally, allow only a list, or exclude a list. Accounts and Organizations remain available." },
      { title: "Review exceptions", body: "Grant Briefcase to the editorial team, for example. Check individual and team exclusions before expecting a member to get in. An exclusion overrides a grant." },
      { title: "Verify enforcement", body: "Check the affected work account and its activity after the change. Accounts revokes affected credentials and proofs when access is withdrawn. An app verifying a token offline may continue to accept it until it expires." },
    ],
    action: organizations,
  },
  "work-activity": {
    icon: ClipboardList,
    title: "Review work activity",
    summary: "Trace a sign-in or policy change to the right work identity.",
    steps: [
      { title: "Identify the actor", body: "Start with the full work handle. A sign-in by si:scout.studio belongs to the company agent, even if Alex originally created it." },
      { title: "Check the work log", body: "In Organizations, use an account with permission to review the relevant activity. Compare the time, account and app with the event you’re investigating." },
      { title: "Check what changed", body: "Compare nearby team and policy changes with the member’s current access. Confirm the result in Accounts or the affected app before closing the review. Personal and other organizations’ activity stays separate." },
    ],
    action: organizations,
  },
};
