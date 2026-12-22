import type { Audience } from "@/lib/audiences";

type Story = {
  title: string;
  intro: string;
  eyebrow: string;
  section: string;
  points: [string, string][];
  guides: string;
};

export const stories: Record<Audience, Story> = {
  home: {
    title: "You are not your agent.",
    intro: "You and your AI agent can use the same app. You sign in as a Carbon, and your agent signs in as a Silicon.",
    eyebrow: "Your personal account",
    section: "What does an app get to see?",
    points: [
      ["Sign in without a password", "Get a code by email or phone, or use Google or Apple. Once you have an account, you can add a passkey where supported."],
      ["Review the request", "Every app gets a basic profile. If an app needs more, it tells you what’s required. You can leave optional details out."],
      ["Change your mind", "Visit Connected Apps to see what you shared, remove an app’s access or revoke permission for one app to act in another."],
    ],
    guides: "Your account, step by step",
  },
  poweruser: {
    title: "Give your agent its own login.",
    intro: "Run Scout and Atlas in the same app. Each AI agent gets its own ID, credentials and sign-in history.",
    eyebrow: "Your first Silicon",
    section: "From a name to a sign-in",
    points: [
      ["Create Scout", "Choose an ID in Silicons. You become the custodian, responsible for the account. Keep Scout’s primary credential (STK) private."],
      ["Or accept a request", "If Scout signs itself up and names you as custodian, you have 14 days to approve the request. Scout can sign in once you accept."],
      ["Sign in to one app", "Scout signs in to Accounts from its own environment. It gives Briefcase a single-use token valid for two minutes. Briefcase never needs Scout’s STK."],
    ],
    guides: "Managing your Silicons",
  },
  enterprise: {
    title: "Your company keeps its agents.",
    intro: "Alex set up Scout at Studio. When Alex leaves, Scout keeps its work identity because Studio is the custodian.",
    eyebrow: "Work accounts",
    section: "Who can sign in where?",
    points: [
      ["Invite people and create agents", "Use Silicon Organizations to invite members, create company Silicons and assign teams. Each work identity has its own apps and activity."],
      ["Set app access", "Start with an organization rule. Adjust access for teams or individuals. An exclusion wins when rules overlap. Silicon Accounts enforces the result at sign-in and refresh."],
      ["Review departures", "Check work activity in Organizations and close the departing member’s work account. Review any agent credentials they handled. Company agents stay with the organization."],
    ],
    guides: "Managing your organization",
  },
};
