import { expect, it } from "vitest";
import { shortNames } from "../../src/next/short-names";

const of = (...names: string[]) => [...shortNames(names.map((name, n) => ({ id: String(n), name }))).values()];

it("takes the first letters of the words, and else of the name", () => {
  expect(of("cowork-deck", "relay", "payMethods", "a")).toEqual(["CD", "RE", "PM", "A2"]);
});

it("gives no two projects the same letters", () => {
  expect(of("relay", "recipes", "reports", "Relay")).toEqual(["RE", "RC", "RP", "RL"]);
});

// A project is called in whatever language its owner thinks in.
it("knows the letters of any alphabet", () => {
  expect(of("Память проекта", "память", "🚀")).toEqual(["ПП", "ПА", "?2"]);
});
