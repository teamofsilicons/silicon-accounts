"use client";

import { Button } from "@teamofsilicons/silicon-ui/button";
import type { ApiError } from "@/lib/api/errors";
import type { FlowController } from "../flow/controller";
import { useFinePointer } from "../flow/hooks";
import { CodeSent } from "../flow/code-copy";
import type { HostedFlow } from "../flow/model";
import { CodeEntry, FlowAlert, StepHeading, useStepErrors } from "../flow/parts";

export interface VerifyCodeProps {
  flow: HostedFlow;
  ctl: Pick<FlowController, "verify" | "resend" | "switchAccount">;
  notice: ApiError | null;
  onChange: () => void;
}

export function VerifyCode({ flow, ctl, notice, onChange }: VerifyCodeProps) {
  const challenge = flow.challenge;
  const fine = useFinePointer();
  // The flow's own error stays until the Carbon types a code or asks for a new one; their failures show by the field.
  const errors = useStepErrors(flow.error ?? notice);
  if (!challenge) return null;
  const isEmail = challenge.channel === "email";
  const verify = (code: string) => {
    errors.begin();
    return ctl.verify(code);
  };
  const resend = () => {
    errors.begin();
    return ctl.resend();
  };
  return (
    <>
      <StepHeading
        title={isEmail ? "Check your email" : "Check your phone"}
        description={<CodeSent destination={challenge.destination} />}
        noFocus={fine}
      />
      <FlowAlert error={errors.carried} app={flow.app.name} onSwitch={() => ctl.switchAccount()} />
      <CodeEntry
        pinned
        challenge={challenge}
        verify={verify}
        resend={resend}
        submitLabel="Continue"
        aside={<Button variant="link" size="sm" onClick={onChange}>{isEmail ? "Use a Different Email" : "Use a Different Number"}</Button>}
      />
    </>
  );
}
