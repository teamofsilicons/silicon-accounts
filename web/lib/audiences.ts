export const AUDIENCES = {
  home: { label: "Personal", path: "/", guides: ["passkeys", "connected-apps", "work-accounts"] },
  poweruser: { label: "Power users", path: "/poweruser", guides: ["first-sign-in", "agent-access", "handover", "multiple-agents"] },
  enterprise: { label: "Enterprise", path: "/enterprise", guides: ["membership", "company-agents", "app-policy", "work-activity"] },
} as const;
export type Audience = keyof typeof AUDIENCES;
export const audiences = Object.keys(AUDIENCES) as Audience[];
export const guides = audiences.flatMap(key => [...AUDIENCES[key].guides]);
export type Topic = (typeof AUDIENCES)[Audience]["guides"][number];
export const topicPath = (topic: Topic) => `/guides/${topic}`;
export function findTopic(value: string) {
  return guides.find(slug => slug === value);
}
