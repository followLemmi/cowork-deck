/** The files of a message that was sent. */
import { useContext, useEffect, useRef, useState } from "react";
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

/** Fetched once it is in sight, because a long conversation has many. */
function Picture({ file }: { file: Attached }) {
  const host = useContext(FilesOf);
  const session = useContext(Within);
  const [url, setUrl] = useState<string | null>(null);
  const [failed, fail] = useState(false);
  const [large, enlarge] = useState(false);
  const small = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (!host) return;
    let gone = false;
    const get = () => void picture(host, file.id, session).then((u) => { if (!gone) setUrl(u); }, () => { if (!gone) fail(true); });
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
  }, [host, file.id, session]);
  useEffect(() => { if (large) dialog.current?.showModal?.(); }, [large]);
  if (failed) return <FileChip file={file} />;
  return (
    <>
      <button type="button" className="thumb" ref={small} aria-label={`Look at ${file.name}`} title={file.name} disabled={!url} onClick={() => enlarge(true)}>
        {url && <img src={url} alt="" />}
      </button>
      {large && (
        // A click anywhere closes it, and so does Escape.
        <dialog className="enlarged" ref={dialog} aria-label={file.name} onClose={() => enlarge(false)} onClick={() => enlarge(false)}>
          <img src={url!} alt={file.name} />
        </dialog>
      )}
    </>
  );
}
