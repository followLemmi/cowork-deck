/** A project's recipe: what a task's copy needs that git does not carry, and the
 *  commands that say whether the work is right. Nothing in it runs until it is saved. */
import { useEffect, useState } from "react";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import type { Recipe, Workspace } from "./model";
import { Button } from "./parts";

const PARTS: readonly (readonly [keyof Recipe, string, string, string])[] = [
  ["files", "Files", "Copied from the project into each new copy, because git does not carry them.", ".env"],
  ["setup", "Setup", "Run in a new copy, in order. The first that fails stops the rest, and the agent is told why.", "npm ci"],
  ["checks", "Checks", "Say whether the work is right. The agent runs them before it says it is done, and so can you.", "npm test"],
];

const lines = (text: string) => text.split("\n").map((l) => l.trim()).filter(Boolean);
const text = (recipe: Recipe) => Object.fromEntries(PARTS.map(([key]) => [key, recipe[key].join("\n")])) as Record<keyof Recipe, string>;

export function RecipePage({ deck, workspace }: { deck: Deck; workspace: Workspace }) {
  const [read, setRead] = useState<{ draft: Record<keyof Recipe, string>; saved: boolean } | null>(null);
  const [draft, edit] = useState<Record<keyof Recipe, string> | null>(null);
  const [said, say] = useState<{ text: string; bad: boolean } | null>(null);
  const id = workspace.id;

  useEffect(() => {
    let left = false;
    deck.readRecipe(id).then(
      ({ recipe, saved }) => { if (!left) { setRead({ draft: text(recipe), saved }); edit(text(recipe)); } },
      (why) => { if (!left) say({ text: messageOf(why), bad: true }); },
    );
    return () => { left = true; };
  }, [deck, id]);

  const changed = !!read && !!draft && PARTS.some(([key]) => draft[key] !== read.draft[key]);
  const save = () => {
    if (!draft) return;
    const recipe = { files: lines(draft.files), setup: lines(draft.setup), checks: lines(draft.checks) };
    deck.saveRecipe(id, recipe).then(() => {
      setRead({ draft: text(recipe), saved: true });
      edit(text(recipe));
      say({ text: "Saved. New copies are made with it.", bad: false });
    }, (why) => say({ text: messageOf(why), bad: true }));
  };
  const forget = () => deck.saveRecipe(id, null).then(() => deck.readRecipe(id)).then(({ recipe }) => {
    setRead({ draft: text(recipe), saved: false });
    edit(text(recipe));
    say({ text: "Forgotten. Nothing runs in new copies.", bad: false });
  }, (why) => say({ text: messageOf(why), bad: true }));

  return (
    <div className="page scroll recipe">
      <h2 className="title">Recipe <span className="dim">of {workspace.name}</span></h2>
      <p className="lead">
        {read && !read.saved
          ? "A draft read from the project. Nothing in it runs until you save it."
          : "How a task's copy of this project is made ready, and how its work is checked."}
      </p>
      {draft && (
        <form onSubmit={(e) => { e.preventDefault(); save(); }}>
          {PARTS.map(([key, name, about, example]) => (
            <label key={key} className="part">
              <span className="name">{name}</span>
              <span className="dim">{about} One to a line.</span>
              <textarea className="mono" rows={Math.max(2, draft[key].split("\n").length + 1)} spellCheck={false} placeholder={example}
                value={draft[key]} onChange={(e) => { say(null); edit({ ...draft, [key]: e.target.value }); }} />
            </label>
          ))}
          <p className="dim">
            Commands run in the copy with <code className="mono">sh</code>, and each copy has a port of its own
            in <code className="mono">$COWORK_PORT</code>.
          </p>
          <div className="actions">
            <Button look="filled" type="submit" disabled={read?.saved && !changed}>{read?.saved ? "Save" : "Save and use it"}</Button>
            {read?.saved && <Button look="edged" onClick={() => void forget()}>Forget it</Button>}
            {said && <span className={said.bad ? "bad" : "dim"} role={said.bad ? "alert" : "status"}>{said.text}</span>}
          </div>
        </form>
      )}
      {!draft && said && <p className="bad" role="alert">{said.text}</p>}
    </div>
  );
}
