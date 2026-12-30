# The page on a phone

A phone opens the same interface as the window does (`src/next`), over another `Host`
(ADR-0034): `phone-host.ts` reaches the machines it is paired with over iroh in
WebAssembly, `crates/cowork-phone`, and through the relay. The page is static, and
nothing of anybody's machine is in it or passes through whoever serves it.

- `net.ts` keeps the lines: a phone puts the page to sleep, and its network goes away
  without a word. `told.ts` asks the phone for an address that machines send
  notifications to (`daemon/push.rs`), and `public/sw.js` shows them.
- `kept.ts` keeps the key and the list of machines in the page's own storage. Both
  belong to the address the page is at.

## Build

```sh
bash scripts/phone-link.sh   # needs clang, wasm32-unknown-unknown and wasm-bindgen
npm run phone                # into phone/dist
```

## Deploy

```sh
cloud/node_modules/.bin/wrangler deploy --config phone/wrangler.jsonc
```

It is part of every release, or phones go on with the interface of the one before.
It goes to `app.coworkdeck.dev`, whose address is also in `src/next/Machines.tsx`. **It
must stay the same**: another one means pairing every phone again.

A page newer or older than a machine's daemon is let in as long as both speak the same
protocol (`crates/cowork-core/src/wire`), so it can be deployed on its own.
