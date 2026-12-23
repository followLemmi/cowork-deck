/** Files that are dragged into the window. */
import { useEffect, useRef, useState } from "react";

/** After the last sign of a drag, which comes several times a second while there is one. */
const GONE = 400;

/** Whether files are dragged over the window. Leaving it is not told of everywhere. */
export function useDrop(drop: ((data: DataTransfer) => void) | null): boolean {
  const [over, setOver] = useState(false);
  const last = useRef(drop);
  last.current = drop;
  const on = drop !== null;
  useEffect(() => {
    if (!on) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const end = () => { clearTimeout(timer); setOver(false); };
    const dragged = (e: DragEvent) => {
      if (!e.dataTransfer?.types.includes("Files")) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "copy";
      setOver(true);
      clearTimeout(timer);
      timer = setTimeout(end, GONE);
    };
    const dropped = (e: DragEvent) => {
      if (!e.dataTransfer?.types.includes("Files")) return;
      e.preventDefault();
      end();
      last.current?.(e.dataTransfer);
    };
    window.addEventListener("dragover", dragged);
    window.addEventListener("drop", dropped);
    return () => {
      clearTimeout(timer);
      window.removeEventListener("dragover", dragged);
      window.removeEventListener("drop", dropped);
    };
  }, [on]);
  return over;
}

/** Where nothing takes a dropped file, the window must not open it in its own place. */
export function useNoStrayDrops(): void {
  useEffect(() => {
    const none = (e: DragEvent) => {
      if (e.defaultPrevented || !e.dataTransfer?.types.includes("Files")) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "none";
    };
    window.addEventListener("dragover", none);
    window.addEventListener("drop", none);
    return () => {
      window.removeEventListener("dragover", none);
      window.removeEventListener("drop", none);
    };
  }, []);
}
