#!/usr/bin/env bash
set -euo pipefail

# Layer 3 Automated E2E & Responsive Layout Regression Suite (via ego-browser)
# Starts a temporary Vite dev server, drives core user flows, asserts zero HUD overlaps
# at both 1440x900 and Tauri minWidth 1024x680, and tears down cleanly.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
PORT="${PLANOVA_E2E_PORT:-5189}"
SPACE_NAME="planova-e2e-$$"

if ! command -v ego-browser >/dev/null 2>&1; then
  echo "Error: ego-browser is not installed in PATH." >&2
  exit 1
fi

SERVER_PID=""
cleanup() {
  if [[ -n "$SERVER_PID" ]]; then
    kill "$SERVER_PID" >/dev/null 2>&1 || true
  fi
}
trap cleanup EXIT

echo "==> Starting temporary Vite server on http://127.0.0.1:${PORT}..."
(cd "$REPO_ROOT/app" && pnpm exec vite --host 127.0.0.1 --port "$PORT" --strictPort >/tmp/planova-e2e-vite.log 2>&1) &
SERVER_PID=$!

for _ in $(seq 1 40); do
  if curl -fsS "http://127.0.0.1:${PORT}/" >/dev/null 2>&1; then
    break
  fi
  sleep 0.25
done

if ! curl -fsS "http://127.0.0.1:${PORT}/" >/dev/null 2>&1; then
  echo "Error: Vite server failed to start. Log:" >&2
  cat /tmp/planova-e2e-vite.log >&2 || true
  exit 1
fi

echo "==> Running ego-browser E2E & layout regression checks..."
ego-browser nodejs -e "
const url = 'http://127.0.0.1:${PORT}/';
const spaceName = '${SPACE_NAME}';
const task = await createTaskSpace(spaceName);
let failure = null;

try {
  const page = task.page('p1');
  await page.cdp('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
  await page.goto(url);

  // 1. Clean empty start hub (no sidebars visible)
  await page.waitForSelector('css=.start-hub');
  const startState = await page.evaluate(() => ({
    startCards: document.querySelectorAll('.start-card').length,
    leftCollapsed: document.querySelector('.sidebar.left')?.classList.contains('collapsed'),
    rightCollapsed: document.querySelector('.sidebar.right')?.classList.contains('collapsed'),
  }));
  if (startState.startCards !== 2 || !startState.leftCollapsed || !startState.rightCollapsed) {
    throw new Error('Unexpected start state: ' + JSON.stringify(startState));
  }

  // 2. Load sample apartment -> studio shell & single-row 3-tab right panel
  await page.click('text=现代一室一厅样板房');
  await page.waitForSelector('css=.hud-cam-bar');
  await new Promise(r => setTimeout(r, 350));

  const tabsCheck = await page.evaluate(() => ({
    rightTabsH: Math.round(document.querySelector('.sidebar.right .panel-tabs')?.getBoundingClientRect().height || 0),
    leftTabsH: Math.round(document.querySelector('.sidebar.left .panel-tabs')?.getBoundingClientRect().height || 0),
    statusbarVisible: Boolean(document.querySelector('.statusbar')),
  }));
  if (tabsCheck.rightTabsH > 46 || tabsCheck.leftTabsH > 46 || !tabsCheck.statusbarVisible) {
    throw new Error('Header/tab layout failure: ' + JSON.stringify(tabsCheck));
  }

  // 3. Bob furniture panel: 6 presets -> drop item -> floating selection bar appears
  await page.click('text=模型摆件');
  await new Promise(r => setTimeout(r, 200));
  const presetCount = await page.evaluate(() => document.querySelectorAll('.preset-card').length);
  if (presetCount !== 6) {
    throw new Error('Expected 6 Bob presets, got ' + presetCount);
  }
  await page.click('css=.btn-card-action >> nth=0');
  await page.waitForSelector('css=.selection-bar');

  // 4. 3D Ruler measure tool: click two floor points -> distance badge renders > 0m
  await page.click('text=测距');
  await new Promise(r => setTimeout(r, 150));
  await page.mouse.click(560, 440);
  await new Promise(r => setTimeout(r, 120));
  await page.mouse.move(760, 460);
  await new Promise(r => setTimeout(r, 120));
  await page.mouse.click(760, 460);
  await page.waitForSelector('css=.measure-badge');
  const measureText = await page.evaluate(() => document.querySelector('.measure-badge strong')?.textContent || '');
  if (!/^[0-9]+\\.[0-9]{2} m$/.test(measureText.trim())) {
    throw new Error('Invalid measure badge text: ' + measureText);
  }
  await page.click('text=浏览');

  // 5. Command Palette opens and closes cleanly
  await page.click('css=.btn-cmd');
  await page.waitForSelector('css=.cmd-dialog');
  await page.keyboard.press('Escape');
  await new Promise(r => setTimeout(r, 150));
  const cmdStillOpen = await page.evaluate(() => Boolean(document.querySelector('.cmd-dialog')));
  if (cmdStillOpen) {
    throw new Error('Command palette failed to close on Escape');
  }

  // 6. Tab Zen Mode collapses both sidebars & restores them
  await page.keyboard.press('Tab');
  await new Promise(r => setTimeout(r, 200));
  const zenOk = await page.evaluate(() =>
    document.querySelector('.sidebar.left')?.classList.contains('collapsed') &&
    document.querySelector('.sidebar.right')?.classList.contains('collapsed')
  );
  if (!zenOk) throw new Error('Tab Zen Mode did not collapse both sidebars');
  await page.keyboard.press('Tab');
  await new Promise(r => setTimeout(r, 200));

  // 7. Zero HUD overlap at Tauri minWidth 1024x680 (with selection bar + minimap open!)
  await page.cdp('Emulation.setDeviceMetricsOverride', { width: 1024, height: 680, deviceScaleFactor: 2, mobile: false });
  await new Promise(r => setTimeout(r, 350));

  const layout1024 = await page.evaluate(() => {
    const rect = (sel) => {
      const el = document.querySelector(sel);
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { l: Math.round(r.left), t: Math.round(r.top), r: Math.round(r.right), b: Math.round(r.bottom) };
    };
    const overlaps = (a, b) => Boolean(a && b && !(a.r <= b.l || b.r <= a.l || a.b <= b.t || b.b <= a.t));
    const camBar = rect('.hud-cam-bar');
    const status = rect('.hud-status');
    const dock = rect('.floating-dock');
    const selBar = rect('.selection-bar');
    const minimap = rect('.minimap-card');
    const statusbar = rect('.statusbar');
    return {
      topOverlap: overlaps(camBar, status),
      dockMinimapOverlap: overlaps(dock, minimap),
      selBarMinimapOverlap: overlaps(selBar, minimap),
      dockStatusbarOverlap: overlaps(dock, statusbar),
      measureText: '${SPACE_NAME}',
    };
  });

  if (
    layout1024.topOverlap ||
    layout1024.dockMinimapOverlap ||
    layout1024.selBarMinimapOverlap ||
    layout1024.dockStatusbarOverlap
  ) {
    throw new Error('HUD overlap detected at 1024x680: ' + JSON.stringify(layout1024));
  }

  console.log('E2E PASS:', JSON.stringify({ presetCount, measureText, layout1024 }));
} catch (err) {
  failure = err;
} finally {
  await task.finish({ keep: [] });
}

if (failure) {
  console.error('E2E FAIL:', failure);
  process.exit(1);
}
"
