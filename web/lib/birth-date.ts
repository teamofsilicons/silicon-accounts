/**
 * Dates of birth as people type and read them: three parts, the month by name, the same words everywhere ("4 March
 * 1990"). The API decides (`accounts_core::birth_date`); these checks only spare a round trip.
 *
 * Nothing here knows an age an app asks for, and no message names one: a page that asks must not hint at an answer.
 */
import type { DateString } from "./api/types";

/** A date while it is typed: any part may still be empty. `month` is "1" to "12". */
export interface BirthDateParts {
  day: string;
  month: string;
  year: string;
}

export type BirthDatePart = keyof BirthDateParts;

export const NO_BIRTH_DATE: BirthDateParts = { day: "", month: "", year: "" };

export const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"] as const;

/** Until this age by the date given, a Carbon can't move it to an earlier one alone (OLDEST_LIMIT in accounts_core). */
const FREELY_CHANGED_FROM = 21;

const pad = (value: number, width = 2) => String(value).padStart(width, "0");

/** "YYYY-MM-DD" → its parts; empty parts for anything else. */
export function birthDateParts(value: string | null | undefined): BirthDateParts {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value ?? "");
  return match ? { day: String(Number(match[3])), month: String(Number(match[2])), year: String(match[1]) } : NO_BIRTH_DATE;
}

/** The parts as the API takes them; null while a part is missing or the date can't be one of birth. */
export function birthDateOf({ day, month, year }: BirthDateParts, today = new Date()): DateString | null {
  if (!/^\d{1,2}$/.test(day) || !/^\d{1,2}$/.test(month) || !/^\d{4}$/.test(year)) return null;
  const [d, m, y] = [Number(day), Number(month), Number(year)];
  const date = new Date(y, m - 1, d);
  // February 30 would roll over into March.
  if (date.getFullYear() !== y || date.getMonth() !== m - 1 || date.getDate() !== d) return null;
  if (y < 1900 || date >= new Date(today.getFullYear(), today.getMonth(), today.getDate())) return null;
  return `${pad(y, 4)}-${pad(m)}-${pad(d)}`;
}

/** What is wrong with a typed date, in one line for the three fields; null when it can be sent. */
export function birthDateProblem(parts: BirthDateParts, today = new Date()): string | null {
  if (!parts.day || !parts.month || !parts.year) return "Please fill in the day, the month and the year.";
  return birthDateOf(parts, today) ? null : "That date doesn’t fit. Please check the day, the month and the year.";
}

/** The field to go back to: the first empty one, else the day. */
export function partToFix(parts: BirthDateParts): BirthDatePart {
  return (["day", "month", "year"] as const).find(part => !parts[part]) ?? "day";
}

/** "1990-03-04" → "4 March 1990"; the value itself for anything else. */
export function birthDateInWords(value: DateString): string {
  const { day, month, year } = birthDateParts(value);
  const name = MONTHS[Number(month) - 1];
  return name ? `${day} ${name} ${year}` : value;
}

/** Whether a date somebody gave can't be moved to an earlier one by themselves (the API answers 403 `dob_locked`). */
export function birthDateIsHeld(value: DateString, today = new Date()): boolean {
  const { day, month, year } = birthDateParts(value);
  if (!year) return false;
  return new Date(Number(year) + FREELY_CHANGED_FROM, Number(month) - 1, Number(day)) > today;
}
