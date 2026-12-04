// Makes SnapEye in the browser installable and available offline: the app's own files are kept
// on the device, and everything else goes to the network as usual. Nothing user-made is stored here.
const CACHE = "snapeye-app-v1";
const FILES = ["./", "app.css", "app.js", "engine.js", "lib.js", "phone.js", "camera/", "camera/camera.js", "guest/", "guest/guest.js", "vendor/jsqr-1.4.0.js", "vendor/qrcode-generator-1.4.4.js", "icon-192.png", "icon-512.png", "../assets/site.css", "../favicon.svg"];

self.addEventListener("install", (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(FILES)).then(() => self.skipWaiting()));
});
self.addEventListener("activate", (e) => {
  e.waitUntil(caches.keys().then((ks) => Promise.all(ks.filter((k) => k !== CACHE).map((k) => caches.delete(k)))).then(() => self.clients.claim()));
});
// Fresh when online, cached when not.
self.addEventListener("fetch", (e) => {
  if (e.request.method !== "GET" || new URL(e.request.url).origin !== location.origin) return;
  e.respondWith(
    fetch(e.request).then((r) => { const copy = r.clone(); caches.open(CACHE).then((c) => c.put(e.request, copy)); return r; }).catch(() => caches.match(e.request)),
  );
});
