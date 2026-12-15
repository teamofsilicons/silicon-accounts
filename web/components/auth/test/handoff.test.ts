import assert from "node:assert/strict";
import { test } from "node:test";
import { cardAt, handoffTiming, MOTION_MS, sealAt, targetsFor, transferAt } from "../steps/handoff-motion";

test("the cards fade in from left to right and the full fan holds for at least 400 ms", () => {
  for (let count = 1; count <= 7; count++) {
    for (let i = 0; i < count; i++) {
      const start = cardAt(0, i, count);
      assert.equal(start.opacity, 0);
      assert.ok(start.x > 32 && start.y > -86);
      const shown = { ...start, opacity: 1 };
      assert.deepEqual(cardAt(700, i, count), shown);
      assert.deepEqual(cardAt(1100, i, count), shown);
      const midway = cardAt(270 + 50 * i, i, count);
      assert.ok(midway.opacity > 0 && midway.opacity < 1);
      assert.deepEqual(midway, { ...start, opacity: midway.opacity });
      if (i) assert.ok(cardAt(270 + 50 * i, i - 1, count).opacity > midway.opacity);
    }
  }
  assert.equal(transferAt(1100, true).visible, 0);
});

test("outside cards gather first and the lock travels after the fan disappears", () => {
  for (let count = 1; count <= 7; count++) {
    for (let i = 0; i < count; i++) assert.equal(cardAt(1970, i, count).opacity, 0);
  }
  assert.ok(cardAt(1790, 2, 5).y < cardAt(1790, 0, 5).y);
  assert.equal(transferAt(2070, false).s, 0);
  const lock = transferAt(2610, false);
  assert.equal(lock.enter, 1);
  assert.equal(lock.exit, 0);
  assert.equal(lock.slot, 1);
  assert.equal(transferAt(3110, true).exit, 1);
  assert.equal(sealAt(3250).fade, 0);
});

test("one, two, three and grouped receivers stay within the same stage", () => {
  for (const [apps, expected] of [[1, 1], [2, 2], [3, 3], [4, 1], [12, 1]]) {
    const targets = targetsFor(apps);
    assert.equal(targets.length, expected);
    assert.equal(Boolean(targets[0].grouped), apps >= 4);
    targets.forEach(({ y, size }, i) => {
      assert.ok(Math.abs(y) + size < 90);
      if (i) assert.ok(y - targets[i - 1].y > size * 2);
      assert.deepEqual(sealAt(MOTION_MS, i, expected), sealAt(MOTION_MS));
    });
  }
  assert.ok(sealAt(3360, 0, 3).fade > sealAt(3360, 2, 3).fade);
});

test("automatic return is 1.5 seconds after the last lock clicks, including grouped apps and no cards", () => {
  for (const apps of [1, 2, 3, 4, 12]) {
    const count = targetsFor(apps).length;
    for (const cards of [0, 1, 7]) {
      const { startAt, redirectAfter } = handoffTiming(cards, count);
      const contact = startAt + redirectAfter - 1500;
      assert.equal(startAt, cards ? 0 : 1100);
      assert.ok(sealAt(contact - 1, count - 1, count).latch < 9);
      assert.equal(sealAt(contact, count - 1, count).latch, 9);
      assert.ok(startAt + redirectAfter > MOTION_MS);
    }
  }
});

test("the check bends into an open shackle, latches and holds until redirect", () => {
  const check = sealAt(3620), open = sealAt(4085), locked = sealAt(MOTION_MS);
  assert.equal(check.fade, 1);
  assert.equal(check.reveal, 1);
  assert.equal(check.body, 0);
  assert.notEqual(check.stroke, open.stroke);
  assert.equal(open.body, 1);
  assert.equal(open.latch, 0);
  assert.equal(open.stroke, locked.stroke);
  assert.equal(locked.latch, 9);
  assert.equal(locked.blur, 0);
  assert.deepEqual(locked, sealAt(handoffTiming(2, 1).redirectAfter + 1000));
});
