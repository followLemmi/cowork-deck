/** The menu that says how this window looks, and what it tells of. */
import { useContext, useEffect, useId, useRef, useState } from "react";
import { apply, onSystemChange, resolved, save, saved, type Appearance } from "./appearance";
import { NoticesIn } from "./notices";
import { Button, Choice, Icon } from "./parts";

export function Look() {
  const [open, setOpen] = useState(false);
  const [chosen, setChosen] = useState<Appearance>(saved);
  const around = useRef<HTMLDivElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const id = useId();
  const notices = useContext(NoticesIn);

  useEffect(() => {
    apply(chosen);
    return onSystemChange(() => apply(chosen));
  }, [chosen]);

  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (!around.current?.contains(e.target as Node)) setOpen(false);
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      setOpen(false);
      opener.current?.focus();
    };
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", away);
      document.removeEventListener("keydown", escape);
    };
  }, [open]);

  const choose = (change: Partial<Appearance>) => {
    const next = { ...chosen, ...change };
    setChosen(next);
    save(next);
  };

  return (
    <div className="look" ref={around}>
      <Button ref={opener} className="square" aria-label="Appearance" title="Appearance"
        aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen(!open)}>
        <Icon name="look" />
      </Button>
      {open && (
        <div id={id} className="menu" role="group" aria-label="Appearance">
          <Choice label="Theme" value={chosen.theme} onChange={(theme) => choose({ theme })}
            options={[["system", "System"], ["light", "Light"], ["dark", "Dark"]]} />
          <Choice label="Surfaces" value={resolved(chosen).glass ? "glass" : "solid"}
            onChange={(to) => choose({ glass: to === "glass" })}
            options={[["glass", "Glass"], ["solid", "Solid"]]} />
          {notices && (
            <Choice label="Notifications" value={notices.level} onChange={notices.choose}
              options={[["all", "All"], ["needed", "Needs me"], ["none", "Off"]]} />
          )}
        </div>
      )}
    </div>
  );
}
