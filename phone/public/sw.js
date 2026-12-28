// Shows what a machine sends while the page sleeps. Nothing is kept for use without a
// network: there is nothing to do here without one.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("push", (e) => {
  let said = {};
  try { said = e.data.json(); } catch { /* Something has to be shown in any case. */ }
  const { title = "Cowork", body = "", machine, session } = said;
  const to = machine && session ? `#see/${machine}/${encodeURIComponent(session)}` : "";
  e.waitUntil(self.registration.showNotification(title, { body, icon: "icon.png", tag: session, data: to }));
});
self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const to = e.notification.data ?? "";
  e.waitUntil(self.clients.matchAll({ type: "window", includeUncontrolled: true }).then(([page]) => {
    if (!page) return self.clients.openWindow(`./${to}`);
    page.postMessage(to);
    return page.focus();
  }));
});
