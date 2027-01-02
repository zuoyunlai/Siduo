// C5: Minimal Service Worker for PWA support.
// - Offline cache for app shell (static assets)
// - Push notification subscription registration
// - No complex routing — the app is served from /acp WebSocket anyway.

const CACHE_NAME = "siduo-shell-v1";
const APP_SHELL = [
  "/",
  "/index.html",
  "/siduo.svg",
  "/manifest.json",
];

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches.open(CACHE_NAME).then((cache) => cache.addAll(APP_SHELL)).then(() => self.skipWaiting())
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches.keys().then((keys) =>
      Promise.all(
        keys.filter((key) => key !== CACHE_NAME).map((key) => caches.delete(key))
      )
    ).then(() => self.clients.claim())
  );
});

self.addEventListener("fetch", (event) => {
  const { request } = event;
  // Only handle GET requests; skip WebSocket and API calls.
  if (request.method !== "GET") return;
  if (request.url.includes("/acp") || request.url.includes("/api/")) return;

  event.respondWith(
    caches.match(request).then((cached) => {
      return (
        cached ||
        fetch(request).then((response) => {
          // Cache successful same-origin responses.
          if (response.ok && new URL(request.url).origin === self.location.origin) {
            const clone = response.clone();
            caches.open(CACHE_NAME).then((cache) => cache.put(request, clone));
          }
          return response;
        })
      );
    })
  );
});

// Push notifications — governance events (decision prompts, snapshots, etc.)
self.addEventListener("push", (event) => {
  const data = event.data?.json() ?? {};
  const title = data.title || "司舵";
  const options = {
    body: data.body || "",
    icon: "/siduo.svg",
    badge: "/siduo.svg",
    data: data.data || {},
  };
  event.waitUntil(self.registration.showNotification(title, options));
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  event.waitUntil(
    self.clients.matchAll({ type: "window" }).then((clients) => {
      if (clients.length > 0) {
        return clients[0].focus();
      }
      return self.clients.openWindow("/");
    })
  );
});
