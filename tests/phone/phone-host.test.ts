// @vitest-environment jsdom
import { beforeEach, expect, it, vi } from "vitest";
import type { Kept } from "../../phone/kept";
import { parse, PhoneHosts } from "../../phone/phone-host";

const saved: Kept[] = [];
vi.mock("../../phone/kept", () => ({ save: async (k: Kept) => void saved.push(k), read: async () => undefined }));

const A = "a".repeat(64), B = "b".repeat(64);
const machine = (id: string, name: string) => ({ id, name, relay: "https://relay.example", token: "key", pairedMs: 1 });
let begun = 0, called = "work";
const calls: string[] = [];
const phones = {
  open: async () => ({
    pair: async (_: string, code: string) => { if (code !== "GOOD-CODE") throw "The code is not right."; return "laptop"; },
    attach: async (host: string) => ({ core: () => '{"version":"1.0.0"}', call: async (method: string) => { calls.push(`${host[0]} ${method}`); return JSON.stringify({ ok: method === "this_device" ? { id: host, name: called } : null }); }, close: () => {} }),
    close: async () => {},
  }),
};
const hosts = (...machines: Kept["machines"]) => new PhoneHosts({ key: new Uint8Array(), machines }, phones, "1.0.0", "iPhone", () => void begun++);
beforeEach(() => { saved.length = calls.length = begun = 0; });

it("reads a code as it is and as the link of the picture", () => {
  const code = `${A}:7PVX-YW9B:key@https://relay.example/`;
  const is = { id: A, code: "7PVX-YW9B", token: "key", relay: "https://relay.example/" };
  expect(parse(` ${code}\n`)).toEqual(is);
  expect(parse(`https://app.example/#${code}`)).toEqual(is);
  expect(parse(`https://app.example/#${encodeURIComponent(code)}`)).toEqual(is);
  // A machine with no relay of its own is on the public ones.
  expect(parse(`${A}:7PVX-YW9B`)).toEqual({ id: A, code: "7PVX-YW9B", token: "", relay: "public" });
  expect(() => parse("hello")).toThrow("not a code");
});

it("has the first machine in the place of this one, and never asks it of the others", async () => {
  const all = hosts(machine(A, "home"), machine(B, "work"));
  expect(await all.hostFor(null).call("this_device")).toEqual({ id: A, name: "home" });
  expect(await all.hostFor(null).call("list_hosts")).toEqual([machine(B, "work")]);
  expect(calls).toEqual([]);
  await all.hostFor(B).attach(() => {});
  await all.hostFor(B).call("workspaces");
  expect(calls).toEqual(["b this_device", "b workspaces"]);
  expect(saved).toHaveLength(0);
});

it("takes over the name a machine was given since it was paired", async () => {
  const all = hosts(machine(A, "home"), machine(B, "work"));
  called = "rack-7";
  await all.hostFor(B).attach(() => {});
  await vi.waitFor(() => expect(all.machines().map((m) => m.name)).toEqual(["home", "rack-7"]));
  called = "work";
  expect(saved).toHaveLength(1);
  expect(begun).toBe(0);
});

it("pairs, says why it did not, and begins anew only when the first machine is another", async () => {
  const all = hosts(machine(A, "home"));
  await expect(all.pair(`${B}:BAD0-CODE:key@https://relay.example`)).rejects.toThrow("The code is not right.");
  expect(saved).toHaveLength(0);
  await all.pair(`${B}:GOOD-CODE:key@https://relay.example`);
  expect(all.machines().map((m) => m.name)).toEqual(["home", "laptop"]);
  expect(begun).toBe(0);
  await all.forget(A);
  expect(all.machines().map((m) => m.name)).toEqual(["laptop"]);
  expect(begun).toBe(1);
});

it("keeps what a notification was pressed for until somebody asks, and only for a machine it knows", () => {
  const all = hosts(machine(A, "home"));
  const went: string[] = [];
  all.seek(B, "s1");
  all.seek(A, "s2");
  all.wanted((m, s) => went.push(`${m[0]} ${s}`));
  all.seek(A, "s3");
  expect(went).toEqual(["a s2", "a s3"]);
});
