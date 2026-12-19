# PROTOTYPE: a browser on another machine (#545)

Throwaway code. It answers one question: is a browser that runs on another machine
bearable to type and scroll in? **Yes.** Conclusions are in ADR-0022, measurements
on #545.

    npm install
    node server.mjs [address]      # DENSITY=2 for a dense screen

Open the printed address. Add `&link=direct`, `relay`, `slow` or `lan` to imitate a
connection, and `&codec=jpeg` for the method that lost. Needs Google Chrome; the
profile is temporary. Ctrl+C ends it.

## How it works

- `server.mjs` runs headless Chrome and drives it over the DevTools protocol.
- `encoder.html`, a page in the same Chrome, captures the tab and encodes VP9 with
  the browser's own encoder. Frames nobody has seen yet are replaced, never queued.
- `client.html` decodes with WebCodecs and returns input.
- `inject.js` runs in each page and reports what a picture lacks: the cursor, the
  list of a `<select>`, the copied text.

`bench.py` measures in WebKitGTK 2.52, the engine Tauri uses on Linux, on a private
display.

## Limits

- The connection is imitated in the server; iroh is not wired in.
- A new tab replaces the view. No downloads, no sound, no list of tabs.
- Both ends ran on one machine without a GPU.
- Not run on macOS, where the client is another WebKit.
