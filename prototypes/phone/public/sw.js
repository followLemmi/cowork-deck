// PROTOTYPE (#717). Shows what is pushed while the page is closed.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("push", (e) => {
  const { title, body } = e.data?.json() ?? { title: "cowork-deck", body: "" };
  e.waitUntil(self.registration.showNotification(title, { body, icon: "icon.png" }));
});
self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  e.waitUntil(self.clients.matchAll({ type: "window" }).then((all) => (all[0] ? all[0].focus() : self.clients.openWindow("./"))));
});
