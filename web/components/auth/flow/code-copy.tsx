import { Button } from "@teamofsilicons/silicon-ui/button";
import styles from "./flow.module.css";

export function CodeSent({ destination }: { destination: string }) {
  return <>We sent a 6 digit code to <strong className={styles.codeAddress}>{destination}</strong>. Valid for 10 mins</>;
}

export function incorrectCode(destination: string, left?: number | null): string {
  const warning = left && left > 0 && left <= 3 ? ` ${left} more ${left === 1 ? "try" : "tries"} left.` : "";
  return `Incorrect code.${warning} Please check ${destination} for the latest code.`;
}

export function ExpiredCode({ onRequest, sending }: { onRequest: () => void; sending: boolean }) {
  return (
    <p className={styles.expired} role="alert">
      The code has expired.{" "}
      <Button type="button" variant="link" size="sm" disabled={sending} onClick={onRequest}>Request a new code.</Button>
    </p>
  );
}
