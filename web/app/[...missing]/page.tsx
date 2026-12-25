/**
 * Every address no other route takes: a real 404 with this site's own page (app/not-found.tsx). Vercel answers an
 * unmatched address with its plain text otherwise, because the not-found page is rendered per request (its CSP nonce).
 */
import { notFound } from "next/navigation";

export default function Missing(): never {
  notFound();
}
