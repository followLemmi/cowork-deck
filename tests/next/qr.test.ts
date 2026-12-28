import { expect, it } from "vitest";
import { qr } from "../../src/next/qr";

/** Both were compared with another encoder, as was every version from 1 to 20 with each mask. */
it("draws what a camera reads", () => {
  expect(qr("hi").map((r) => r.map((d) => (d ? "#" : ".")).join(""))).toEqual([
    "#######..####.#######", "#.....#..##.#.#.....#", "#.###.#.##.##.#.###.#", "#.###.#.##..#.#.###.#", "#.###.#.#..##.#.###.#",
    "#.....#.##..#.#.....#", "#######.#.#.#.#######", "........#.###........", "#.#####.....#.#####..", ".###.#.#..#.#..#....#",
    "..##..##.#.#.#..####.", "###.#....#.....##.#..", "###.#.#....#.#..#.#.#", "........#..####..#..#", "#######...#.#.##...#.",
    "#.....#.#######..#..#", "#.###.#.#...#..#..#..", "#.###.#.###.#..#..#..", "#.###.#.#..#.#..###..", "#.....#..##....##.#..",
    "#######.#.##.#..####.",
  ]);
});

it("is as large as the text needs, and no larger than it can be", () => {
  expect(qr("a".repeat(213))).toHaveLength(57);
  expect(qr("a".repeat(214))).toHaveLength(61);
  expect(() => qr("a".repeat(700))).toThrow("too long");
});
