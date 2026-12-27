// Run after ui-shots with caption-buttons.json and optionally process-menu-overflow.json.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { pixels } from "./lib/capture-pixels.mjs";
import { frameMetrics } from "./lib/caption-pixels.mjs";

const [label, menuLabel] = process.argv.slice(2);
assert(label && [label, menuLabel].every(v => v === undefined || /^[a-z0-9-]+$/.test(v)),
  "usage: node scripts/check-caption.mjs <caption-buttons-label> [process-menu-overflow-label]");
const windowShots = {
  dark: "initial", light: "initial",
  "dark-hover-close": "initial", "dark-hover-minimize": "initial", "dark-hover-maximize": "initial",
  "dark-narrow-side": "narrow-side", "dark-narrow": "narrow-side",
  "dark-scaled-125": "scaled-125", "dark-scaled": "scaled",
};
const menuShots = {
  "overflow-menu": "caption-menu", "overflow-priority": "caption-priority",
  "overflow-cores": "caption-cores", "bottom-menu-item": "caption-bottom",
};
check(label, windowShots, false);
if (menuLabel) check(menuLabel, menuShots, true);

function check(label, captures, menuOpen) {
  const dir = join("target", "native-validation", label);
  const { events } = JSON.parse(readFileSync(join(dir, "results.json"), "utf8"));
  const hits = events.filter(e => e.event === "ui-caption");
  assert(hits.length > 0, "missing native hit tests");
  const required = ["minimize", "maximize", "close", "keepOnTopIsClient", "underCaptionsDrags"];
  // The page bar can sit behind a menu. The window controls must stay clear.
  if (!menuOpen) required.push("actionsAreClient", "stretchDrags");
  for (const e of hits) {
    for (const key of required) {
      assert(e[key], `${e.label}: ${key}`);
    }
  }
  for (const [name, state] of Object.entries(captures)) {
    const layout = events.find(e => e.event === "ui-layout" && e.label === state);
    assert(layout, `missing layout for ${state}`);
    assert(hits.some(e => e.label === state), `missing native hit test for ${state}`);
    const { lights, corners } = frameMetrics(pixels(join(dir, name + ".png")), layout);
    console.log(JSON.stringify({ name, scale: layout.scaleFactor, lights, corners }));
    for (const [i, light] of lights.entries()) {
      assert(light, `${name}: light ${i} not found`);
      assert(Math.abs(light.x - 26 - i * 20) <= 0.8 && Math.abs(light.y - 26) <= 0.8, `${name}: light ${i} moved`);
      assert(Math.abs(light.w - 12) < 2 && Math.abs(light.h - 12) < 2, `${name}: light ${i} clipped`);
    }
    for (const [i, corner] of corners.entries()) {
      assert.equal(corner.outside, 0, `${name}: non-client border in corner ${i}`);
      assert(corner.blended >= 8, `${name}: aliased or missing arc in corner ${i}`);
    }
  }
}
