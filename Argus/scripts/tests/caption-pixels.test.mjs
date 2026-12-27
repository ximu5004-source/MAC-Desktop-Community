import assert from "node:assert/strict";
import { test } from "node:test";
import { frameMetrics } from "../lib/caption-pixels.mjs";

function sample(scale, sharp = false) {
  const w = 240 * scale, h = 140 * scale, r = Math.round(26 * scale);
  const width = w + 16, height = h + 8;
  const image = { width, height, data: Buffer.alloc(3 * width * height), channels: 3 };
  const put = (x, y, color) => image.data.set(color, 3 * (y * width + x + 8));
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const dx = Math.max(0, r - Math.min(x + 0.5, w - x - 0.5));
      const dy = Math.max(0, r - Math.min(y + 0.5, h - y - 0.5));
      const inside = r - Math.hypot(dx, dy);
      const coverage = sharp ? Number(inside > 0) : Math.min(1, Math.max(0, 0.5 + inside));
      put(x, y, Array(3).fill(Math.round(coverage * 90)));
    }
  }
  const colors = [[255, 95, 87], [254, 188, 46], [40, 200, 64]];
  colors.forEach((color, i) => {
    const left = Math.round((20 + 20 * i) * scale), top = Math.round(20 * scale);
    for (let y = top; y < top + 12 * scale; y++) {
      for (let x = left; x < left + 12 * scale; x++) put(x, y, color);
    }
  });
  const read = () => frameMetrics(image, { nativeWindow: { width: w, height: h }, scaleFactor: scale });
  return { put, read };
}

test("caption centres use client coordinates and all four curves have fractional coverage", () => {
  for (const scale of [1, 1.25, 1.5]) {
    const { lights, corners } = sample(scale).read();
    assert.deepEqual(lights, [26, 46, 66].map(x => ({ x, y: 26, w: 12, h: 12 })));
    for (const corner of corners) {
      assert.equal(corner.outside, 0);
      assert(corner.blended >= 8);
    }
  }
});

test("the frame measurement distinguishes a stray window pixel from a hard mask", () => {
  const { put, read } = sample(1, true);
  put(239, 139, [73, 73, 73]);
  const { corners } = read();
  assert.deepEqual(corners.map(c => c.outside), [0, 0, 0, 1]);
  assert.deepEqual(corners.map(c => c.blended), [0, 0, 0, 0]);
});
