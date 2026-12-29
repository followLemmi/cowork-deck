/** The files of a message that was sent. */
import { useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { FilesOf, picture, sizeOf, Within, type Attached } from "./attach";
import { Icon } from "./parts";

export function Attachments({ files }: { files: Attached[] }) {
  return (
    <ul className="attached" aria-label="Attached files">
      {files.map((f) => <li key={f.id}>{f.image ? <Picture file={f} /> : <FileChip file={f} />}</li>)}
    </ul>
  );
}

const FileChip = ({ file }: { file: Attached }) => (
  <span className="chip" title={file.path}><Icon name="file" /><span className="cut">{file.name}</span><span className="dim">{sizeOf(file.size)}</span></span>
);

function Picture({ file }: { file: Attached }) {
  const host = useContext(FilesOf);
  const session = useContext(Within);
  const get = useCallback(() => (host ? picture(host, file.id, session) : null), [host, file.id, session]);
  return <Thumb name={file.name} get={get} instead={<FileChip file={file} />} />;
}

/** A picture, small until it is clicked. Fetched once it is in sight, because a long
 *  conversation has many. `instead` is for one that cannot be had. */
export function Thumb({ name, get: fetch, instead, look = "thumb" }: { name: string; get: () => Promise<string> | null; instead: ReactNode; look?: string }) {
  const [url, setUrl] = useState<string | null>(null);
  const [failed, fail] = useState(false);
  const [large, enlarge] = useState(false);
  const small = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    let gone = false;
    const get = () => void fetch()?.then((u) => { if (!gone) setUrl(u); }, () => { if (!gone) fail(true); });
    if (typeof IntersectionObserver === "undefined") {
      get();
      return () => { gone = true; };
    }
    const seen = new IntersectionObserver((all) => {
      if (!all.some((e) => e.isIntersecting)) return;
      seen.disconnect();
      get();
    }, { rootMargin: "400px" });
    seen.observe(small.current!);
    return () => { gone = true; seen.disconnect(); };
  }, [fetch]);
  useEffect(() => { if (large) dialog.current?.showModal?.(); }, [large]);
  if (failed) return <>{instead}</>;
  return (
    <>
      <button type="button" className={look} ref={small} aria-label={`Look at ${name}`} title={name} disabled={!url} onClick={() => enlarge(true)}>
        {url && <img src={url} alt="" />}
      </button>
      {large && (
        // A click anywhere closes it, and so does Escape.
        <dialog className="enlarged" ref={dialog} aria-label={name} onClose={() => enlarge(false)} onClick={() => enlarge(false)}>
          <img src={url!} alt={name} />
        </dialog>
      )}
    </>
  );
}
