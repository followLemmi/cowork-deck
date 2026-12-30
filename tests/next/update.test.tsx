// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Host } from "../../src/next/host";
import { UpdateNotice, Updates, useUpdate } from "../../src/next/update";

let root: Root;
let page: HTMLElement;
const install = vi.fn<() => Promise<void>>();
const check = vi.fn<() => Promise<{ version: string; alone: boolean } | null>>();
const open = vi.fn();
let host: Host;
let core: string | null;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  localStorage.clear();
  core = null;
  vi.resetAllMocks();
  check.mockResolvedValue({ version: "0.8.0", alone: true });
  host = { update: { check, install }, open } as unknown as Host;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

function Shown({ host }: { host: Host }) {
  const update = useUpdate(host, core);
  return <Updates value={update}>{update.version && !update.put && <UpdateNotice />}</Updates>;
}
const show = () => act(async () => root.render(<Shown host={host} />));
const press = (name: string) => act(async () => [...page.querySelectorAll("button")].find((b) => b.textContent === name)!.click());

it("offers a newer release and installs it once asked to", async () => {
  await show();
  expect(page.textContent).toContain("Version 0.8.0 is out.");
  expect(install).not.toHaveBeenCalled();
  install.mockReturnValue(new Promise(() => {}));
  await press("Install");
  expect(install).toHaveBeenCalledOnce();
  expect(page.textContent).toContain("Installing version 0.8.0.");
  expect(page.querySelector("button")).toBeNull();
});

it("says why it could not be installed, and leads to its page", async () => {
  await show();
  install.mockRejectedValue("No room on the disk.");
  await press("Install");
  expect(page.querySelector("[role=alert]")?.textContent).toContain("No room on the disk.");
  await press("Get it by hand");
  expect(open).toHaveBeenCalledWith("https://github.com/followLemmi/cowork-deck/releases/latest");
});

it("is quiet about one that was put off, and not about the next", async () => {
  vi.useFakeTimers();
  await show();
  await press("Later");
  expect(page.textContent).toBe("");
  act(() => root.unmount());
  root = createRoot(page);
  await show();
  expect(page.textContent).toBe("");
  check.mockResolvedValue({ version: "0.9.0", alone: true });
  await act(() => vi.advanceTimersByTimeAsync(12 * 60 * 60 * 1000));
  expect(page.textContent).toContain("Version 0.9.0 is out.");
});

it("says nothing without a newer one, offline, or where nothing can be installed", async () => {
  check.mockResolvedValue(null);
  await show();
  expect(page.textContent).toBe("");
  vi.spyOn(console, "warn").mockImplementation(() => {});
  check.mockRejectedValue("offline");
  host = { ...host, update: { check, install } };
  await show();
  expect(page.textContent).toBe("");
  host = { open } as unknown as Host;
  await show();
  expect(page.textContent).toBe("");
});

it("follows a service that was updated from elsewhere, once, and not under somebody's hands", async () => {
  install.mockReturnValue(new Promise(() => {}));
  core = "0.8.0";
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(true);
  await show();
  expect(install).not.toHaveBeenCalled();
  const anew = async () => { act(() => root.unmount()); root = createRoot(page); await show(); };
  focus.mockReturnValue(false);
  await anew();
  expect(install).toHaveBeenCalledOnce();
  await anew();
  expect(install).toHaveBeenCalledOnce();
  // A package of the system would ask for a password with nobody there.
  localStorage.clear();
  check.mockResolvedValue({ version: "0.8.0", alone: false });
  await anew();
  expect(install).toHaveBeenCalledOnce();
});
