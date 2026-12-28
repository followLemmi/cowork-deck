# PROTOTYPE: a phone as a client (#717)

Can a phone's browser be a client of `cowork-deckd`, and what does it take? The pages
are those of `src/next`, unchanged; `phone-host.ts` is another `Host`, over iroh in
WebAssembly (`link/`) and through the relay. Not for `dev`: what it settles goes into
ADR-0034 and the issue.

    cd link && cargo build --release --target wasm32-unknown-unknown   # needs clang
    wasm-bindgen --target web --out-dir ../pkg <target>/phone_link.wasm # 0.2.131
    node push.mjs keys
    npx vite build --config prototypes/phone/vite.config.ts            # from the root
    node prototypes/phone/serve.mjs                                    # 127.0.0.1:4680
    cowork-deckd invite | node prototypes/phone/qr.cjs <page> > qr.svg

The log goes to the machine as an attached file, and so does the address to push to:
`node push.mjs send <file> <title> <body>`.

## So far, in Chrome on a desktop, through our relay

- Pairing 0.4 to 1.3 s, connecting 0.3 to 0.6 s, the module 1.07 MB compressed.
- After the network is gone and back: 1 s to find the line dead, 0.4 s to connect anew
  with a new endpoint. With the old one it once took 3.9 s, as iroh waited before
  trying the relay again.
- An answer cut in the middle was whole after connecting again.

## Three layouts (#721)

`design.html?v=a|b|c`, over invented machines: tabs, pages as in Safari, and one hand.
