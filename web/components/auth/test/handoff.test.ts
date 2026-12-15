import assert from "node:assert/strict";
import { test } from "node:test";
import { cardAt, HANDOFF_MS, MOTION_MS, sealAt, targetsFor, transferAt } from "../steps/handoff-motion";

test("one through seven approved cards fit the fan and finish before the transfer", () => {
  for (let count = 1; count <= 7; count++) {
    for (let i = 0; i < count; i++) {
      const start = cardAt(0, i, count);
      assert.ok(start.x > 32 && start.y > -86 && !start.hidden);
      assert.ok(cardAt(870, i, count).hidden);
    }
  }
  assert.ok(cardAt(690, 2, 5).y < cardAt(690, 0, 5).y);
  assert.equal(transferAt(970, false).s, 0);
  const lock = transferAt(1510, false);
  assert.equal(lock.enter, 1);
  assert.equal(lock.exit, 0);
  assert.equal(lock.slot, 1);
  assert.equal(transferAt(2010, true).exit, 1);
  assert.equal(sealAt(2150).fade, 0);
});

test("one, two, three and grouped receivers stay within the same stage", () => {
  for (const [apps, expected] of [[1, 1], [2, 2], [3, 3], [4, 1], [12, 1]]) {
    const targets = targetsFor(apps);
    assert.equal(targets.length, expected);
    assert.equal(Boolean(targets[0].grouped), apps >= 4);
    targets.forEach(({ y, size }, i) => {
      assert.ok(Math.abs(y) + size < 90);
      if (i) assert.ok(y - targets[i - 1].y > size * 2);
      assert.deepEqual(sealAt(MOTION_MS, i, expected), sealAt(HANDOFF_MS));
    });
  }
  assert.ok(sealAt(2260, 0, 3).fade > sealAt(2260, 2, 3).fade);
});

test("the check bends into an open shackle, latches and holds until redirect", () => {
  const check = sealAt(2520), open = sealAt(2985), locked = sealAt(MOTION_MS);
  assert.equal(check.fade, 1);
  assert.equal(check.reveal, 1);
  assert.equal(check.body, 0);
  assert.notEqual(check.stroke, open.stroke);
  assert.equal(open.body, 1);
  assert.equal(open.latch, 0);
  assert.equal(open.stroke, locked.stroke);
  assert.equal(locked.latch, 9);
  assert.equal(locked.blur, 0);
  assert.ok(MOTION_MS < HANDOFF_MS);
  assert.deepEqual(locked, sealAt(HANDOFF_MS + 1000));
});
