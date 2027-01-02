"use client";

/** turned_away: too young for the app, or for an account at all. OK goes back to the app, which hears what it hears after Cancel. */
import { useState } from "react";
import type { ApiError } from "@/lib/api/errors";
import { TooYoung } from "../flow/birth-date";
import type { FlowController } from "../flow/controller";
import type { HostedFlow } from "../flow/model";

export function TurnedAway({ flow, ctl }: { flow: HostedFlow; ctl: FlowController }) {
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState<ApiError | null>(null);
  const why = flow.turned_away;
  if (!why) return null;
  const leave = async () => {
    setPending(true);
    setProblem(null);
    const failure = await ctl.review(false);
    // On success the page moves on; the button stays busy until it does.
    if (!failure) return;
    setPending(false);
    setProblem(failure);
  };
  return (
    <TooYoung
      minAge={why.min_age}
      app={why.by === "app" ? flow.app.name : undefined}
      support={why.support_email}
      id={flow.signed_in_as?.id}
      retryAt={why.retry_at}
      pending={pending}
      error={problem}
      onLeave={() => void leave()}
    />
  );
}
