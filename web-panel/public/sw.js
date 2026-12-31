const CACHE = "midas-static-v1";
const SHELL = ["/", "/manifest.webmanifest", "/icon.svg"];

// Only the static interface is cached; API, health and session data must never be served from cache.
function isStatic(url) {
  return (
    url.origin === self.location.origin &&
    (url.pathname.startsWith("/assets/") || SHELL.includes(url.pathname))
  );
}

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll(SHELL)));
  self.skipWaiting();
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(
          keys.filter((key) => key !== CACHE).map((key) => caches.delete(key)),
        ),
      )
      .then(() => self.clients.claim()),
  );
});

async function store(request, response) {
  if (response.ok && response.type === "basic") {
    const cache = await caches.open(CACHE);
    await cache.put(request, response.clone());
  }
  return response;
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET") return;
  const url = new URL(request.url);
  if (
    url.origin !== self.location.origin ||
    /^\/(api|health)(\/|$)/.test(url.pathname)
  )
    return;
  if (request.mode === "navigate") {
    event.respondWith(
      fetch(request)
        .then((response) =>
          (response.headers.get("content-type") ?? "").startsWith("text/html")
            ? store(new Request("/"), response)
            : response,
        )
        .catch(() =>
          caches.match("/").then((cached) => cached ?? Response.error()),
        ),
    );
    return;
  }
  if (!isStatic(url)) return;
  event.respondWith(
    caches
      .match(request)
      .then(
        (cached) =>
          cached ?? fetch(request).then((response) => store(request, response)),
      ),
  );
});

// Browsers require that every message is shown, so an unreadable one still says something.
self.addEventListener("push", (event) => {
  let message = {};
  try {
    message = event.data?.json() ?? {};
  } catch {
    // Shown without a text below.
  }
  const text = (value) => (typeof value === "string" ? value : "");
  event.waitUntil(
    self.registration.showNotification(text(message.title) || "MIDAS", {
      body: text(message.body),
      lang: text(message.lang),
      icon: "/icon-192.png",
      badge: "/icon-192.png",
      data: { tenant: text(message.tenant) },
    }),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const tenant = event.notification.data?.tenant ?? "";
  const place = /^[0-9a-f-]{36}$/.test(tenant) ? `/#alerts=${tenant}` : "/";
  event.waitUntil(
    self.clients
      .matchAll({ type: "window", includeUncontrolled: true })
      .then((windows) => {
        const open = windows[0];
        if (!open) return self.clients.openWindow(place);
        open.postMessage({ type: "alerts", tenant });
        return open.focus();
      }),
  );
});
