// Pixel checks for the MAC Desktop frame on WGC's black transparent background.
// Work relative to the actual client. The OS resize strips are not part of it.
import assert from "node:assert/strict";
import { clientOrigin } from "./capture-pixels.mjs";

export function frameMetrics(image, { nativeWindow: client, scaleFactor: scale }) {
  const origin = clientOrigin(image, client);
  const { width, height } = client;
  const r = Math.round(26 * scale);
  assert(scale > 0 && width >= 3 * r && height >= 2 * r);
  assert(origin.x + width <= image.width && origin.y + height <= image.height);
  const offset = (x, y) => ((y + origin.y) * image.width + x + origin.x) * image.channels;
  const { data } = image;
  function light(inside) {
    let left = width, top = height, right = -1, bottom = -1;
    // The app icon and the sidebar selection are outside this region.
    for (let y = 0; y < Math.round(52 * scale); y++) {
      for (let x = 0; x < Math.round(78 * scale); x++) {
        const i = offset(x, y);
        if (!inside(data[i], data[i + 1], data[i + 2])) continue;
        left = Math.min(left, x); right = Math.max(right, x);
        top = Math.min(top, y); bottom = Math.max(bottom, y);
      }
    }
    if (right < left) return null;
    return {
      x: (left + right + 1) / (2 * scale), y: (top + bottom + 1) / (2 * scale),
      w: (right - left + 1) / scale, h: (bottom - top + 1) / scale,
    };
  }
  const lights = [
    light((r, g, b) => r > 224 && g < 127 && b < 127),
    light((r, g, b) => r >= 220 && g > 154 && g < 220 && b < 93),
    light((r, g, b) => g > 162 && r < 92 && b < 131),
  ];
  // The colour of a partially covered pixel falls between the clear exterior
  // and the first pixel inside the arc. Also catch remnants outside the arc.
  const corners = [0, 1, 2, 3].map((corner) => {
    function peak(x, y) {
      const i = offset(corner & 1 ? width - 1 - x : x, corner & 2 ? height - 1 - y : y);
      return Math.max(data[i], data[i + 1], data[i + 2]);
    }
    let outside = 0, blended = 0;
    for (let y = 0; y < r; y++) {
      for (let x = 0; x < r; x++) {
        const delta = Math.hypot(r - x - 0.5, r - y - 0.5) - r;
        const v = peak(x, y);
        if (delta > 1.1 && v > 0) outside++;
        if (Math.abs(delta) < 1.2 && v > 0 && v < peak(x + 1, y + 1) * 0.9) blended++;
      }
    }
    return { outside, blended };
  });
  return { lights, corners };
}
