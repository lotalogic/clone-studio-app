// node tests/page-layout.mjs (Node 24 strips the types itself).
// A web page and the assistant side by side, or one at a time in a narrow
// window; the panel's width; the native page's frame.
import assert from 'node:assert/strict';
import {
  PAGE_MIN,
  PANEL_COLLAPSED,
  PANEL_DEFAULT,
  PANEL_MAX,
  PANEL_MIN,
  pageFrame,
  pageLayout,
  panelWidth,
  shownPanelWidth,
} from '../src/lib/pageLayout.ts';

// Side by side from 900 px; below, the former behaviour.
assert.equal(pageLayout(1440), 'side');
assert.equal(pageLayout(900), 'side');
assert.equal(pageLayout(899), 'stacked');
assert.equal(pageLayout(600), 'stacked');

// The panel: its default, its bounds, and room left for the page.
assert.equal(panelWidth(PANEL_DEFAULT, 1400), PANEL_DEFAULT);
assert.equal(panelWidth(100, 1400), PANEL_MIN);
assert.equal(panelWidth(2000, 1400), PANEL_MAX);
assert.equal(panelWidth(NaN, 1400), PANEL_DEFAULT);
assert.equal(panelWidth(460, 900), 900 - PAGE_MIN);
assert.ok(900 - panelWidth(PANEL_MAX, 900) >= PAGE_MIN);
assert.equal(panelWidth(460, 700), PANEL_MIN, 'never under its minimum');
assert.equal(shownPanelWidth(400, 1400, true), PANEL_COLLAPSED);
assert.equal(shownPanelWidth(400, 1400, false), 400);

// The native page's frame: the area's box, rounded; none when hidden.
assert.deepEqual(pageFrame({left: 10.4, top: 80.6, width: 800.2, height: 600}, true), {x: 10, y: 81, width: 800, height: 600});
assert.equal(pageFrame({left: 0, top: 0, width: 800, height: 600}, false), null);
assert.equal(pageFrame({left: 0, top: 0, width: 0, height: 600}, true), null);
assert.equal(pageFrame(null, true), null);
// Side by side the page's frame stops where the panel starts.
const win = 1400;
const panel = shownPanelWidth(PANEL_DEFAULT, win, false);
const f = pageFrame({left: 0, top: 100, width: win - panel, height: 500}, true);
assert.equal(f.x + f.width, win - PANEL_DEFAULT);
console.log('page layout: ok');
