export const COMPANION_SCREEN_PATH = ".siduo/companion/screen.html";
export const COMPANION_EVENTS_PATH = ".siduo/companion/events.jsonl";

export interface CompanionEvent {
  choice: string;
  label: string;
  at: string;
}

// The companion document is rendered in a sandboxed iframe with
// `allow-scripts` only (no `allow-same-origin`), so from inside the frame
// `window.location.origin` is the opaque "null" and the parent origin cannot
// be read. `"*"` is therefore the only target that reaches the parent; the
// receiving side checks `event.source === iframe.contentWindow` and
// normalizes the payload (see CompanionPanel), so only this frame's messages
// are accepted. Do not drop the source check there.
const BRIDGE_SCRIPT = `<script data-siduo-companion="1">
document.addEventListener("click", function (event) {
  var target = event.target && event.target.closest
    ? event.target.closest("[data-choice]")
    : null;
  if (!target) return;
  event.preventDefault();
  window.parent.postMessage({
    type: "siduo-companion",
    choice: target.getAttribute("data-choice") || "",
    label: (target.textContent || "").trim().slice(0, 200)
  }, "*");
});
</script>`;

const BASE_CSS = `
:root { color-scheme: light dark; }
body {
  margin: 0;
  padding: 16px;
  font: 14px/1.5 system-ui, -apple-system, "Segoe UI", sans-serif;
}
button, [data-choice] { cursor: pointer; }
`.trim();

export function companionDocument(html: string): string {
  if (/<html[\s>]/i.test(html)) {
    if (/<\/body\s*>/i.test(html)) {
      return html.replace(/<\/body\s*>/i, `${BRIDGE_SCRIPT}</body>`);
    }
    return `${html}${BRIDGE_SCRIPT}`;
  }
  return [
    "<!doctype html>",
    '<html><head><meta charset="utf-8">',
    '<meta name="viewport" content="width=device-width, initial-scale=1">',
    `<style>${BASE_CSS}</style></head><body>`,
    html,
    BRIDGE_SCRIPT,
    "</body></html>",
  ].join("");
}

export function normalizeCompanionEvent(
  data: unknown,
): CompanionEvent | null {
  if (!data || typeof data !== "object" || Array.isArray(data)) return null;
  const record = data as Record<string, unknown>;
  if (record.type !== "siduo-companion") return null;
  if (typeof record.choice !== "string") return null;
  const choice = record.choice.trim().slice(0, 500);
  if (!choice) return null;
  const label =
    typeof record.label === "string"
      ? record.label.trim().slice(0, 200)
      : "";
  return { choice, label, at: new Date().toISOString() };
}
