// Unit tests of lib/birth-date.ts: what the three fields of a date of birth accept, say and show.
import assert from "node:assert/strict";
import { test } from "node:test";
import { birthDateInWords, birthDateIsHeld, birthDateOf, birthDateParts, birthDateProblem, NO_BIRTH_DATE, partToFix } from "../lib/birth-date";

const TODAY = new Date(2026, 5, 15);
const parts = (day: string, month: string, year: string) => ({ day, month, year });

test("three parts become the API's date", () => {
  assert.equal(birthDateOf(parts("4", "3", "1990"), TODAY), "1990-03-04");
  assert.equal(birthDateOf(parts("04", "12", "2001"), TODAY), "2001-12-04");
  assert.equal(birthDateOf(parts("29", "2", "2004"), TODAY), "2004-02-29");
});

test("a missing part and a date that can't be one each have their own line, and neither names an age", () => {
  const missing = "Please fill in the day, the month and the year.";
  const wrong = "That date doesn’t fit. Please check the day, the month and the year.";
  for (const typed of [NO_BIRTH_DATE, parts("4", "", "1990"), parts("", "3", "1990"), parts("4", "3", "")]) assert.equal(birthDateProblem(typed, TODAY), missing);
  // No such day, no leap year, half a year, before 1900, today and later.
  for (const typed of [parts("31", "2", "1990"), parts("29", "2", "2003"), parts("0", "3", "1990"), parts("4", "3", "90"), parts("31", "12", "1899"), parts("15", "6", "2026"), parts("16", "6", "2026")]) assert.equal(birthDateProblem(typed, TODAY), wrong);
  assert.equal(birthDateProblem(parts("14", "6", "2026"), TODAY), null);
  assert.equal(birthDateProblem(parts("1", "1", "1900"), TODAY), null);
});

test("the field to go back to is the first empty one, else the day", () => {
  assert.equal(partToFix(NO_BIRTH_DATE), "day");
  assert.equal(partToFix(parts("31", "", "1990")), "month");
  assert.equal(partToFix(parts("31", "2", "")), "year");
  assert.equal(partToFix(parts("31", "2", "1990")), "day");
});

test("a date reads in words, the month by name", () => {
  assert.equal(birthDateInWords("1990-03-04"), "4 March 1990");
  assert.equal(birthDateInWords("2001-12-31"), "31 December 2001");
  assert.equal(birthDateInWords("soon"), "soon");
  assert.deepEqual(birthDateParts("1990-03-04"), parts("4", "3", "1990"));
  assert.deepEqual(birthDateParts(null), NO_BIRTH_DATE);
});

test("a date is held until the 21st birthday by it, and free from that day on", () => {
  assert.equal(birthDateIsHeld("2005-06-16", TODAY), true);
  assert.equal(birthDateIsHeld("2005-06-15", TODAY), false);
  assert.equal(birthDateIsHeld("2012-01-01", TODAY), true);
  assert.equal(birthDateIsHeld("1970-01-01", TODAY), false);
});
