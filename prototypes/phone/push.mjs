// PROTOTYPE (#717). `keys` makes the sender's key; `send <subscription.json> <title> <body>`
// pushes a message, encrypted for the phone (RFC 8291, 8188, 8292).
import c from "node:crypto"; import fs from "node:fs"; import { fileURLToPath } from "node:url";
const file = fileURLToPath(new URL(".vapid.json", import.meta.url)), b = (x) => Buffer.from(x).toString("base64url"), u = (x) => Buffer.from(x, "base64url");
export function encrypt(sub, text) {
  const me = c.createECDH("prime256v1"); me.generateKeys();
  const them = u(sub.keys.p256dh), salt = c.randomBytes(16);
  const hk = (ikm, salt, info, n) => Buffer.from(c.hkdfSync("sha256", ikm, salt, info, n));
  const ikm = hk(me.computeSecret(them), u(sub.keys.auth), Buffer.concat([Buffer.from("WebPush: info\0"), them, me.getPublicKey()]), 32);
  const k = c.createCipheriv("aes-128-gcm", hk(ikm, salt, "Content-Encoding: aes128gcm\0", 16), hk(ikm, salt, "Content-Encoding: nonce\0", 12));
  const size = Buffer.alloc(4); size.writeUInt32BE(4096);
  return Buffer.concat([salt, size, Buffer.from([65]), me.getPublicKey(), k.update(Buffer.concat([Buffer.from(text), Buffer.from([2])])), k.final(), k.getAuthTag()]);
}
const [what, path, title, body] = process.argv.slice(2);
if (what === "keys" && !fs.existsSync(file)) {
  const { privateKey, publicKey } = c.generateKeyPairSync("ec", { namedCurve: "P-256" });
  const { x, y } = publicKey.export({ format: "jwk" });
  fs.writeFileSync(file, JSON.stringify({ public: b(Buffer.concat([Buffer.from([4]), u(x), u(y)])), private: privateKey.export({ format: "jwk" }) }), { mode: 0o600 });
}
if (what === "send") {
  const sub = JSON.parse(fs.readFileSync(path)), v = JSON.parse(fs.readFileSync(file));
  const claims = `${b(JSON.stringify({ typ: "JWT", alg: "ES256" }))}.${b(JSON.stringify({ aud: new URL(sub.endpoint).origin, exp: Math.floor(Date.now() / 1000) + 3600, sub: "https://example.com" }))}`;
  const sig = c.sign("sha256", Buffer.from(claims), { key: c.createPrivateKey({ key: v.private, format: "jwk" }), dsaEncoding: "ieee-p1363" });
  const r = await fetch(sub.endpoint, { method: "POST", headers: { authorization: `vapid t=${claims}.${b(sig)}, k=${v.public}`, "content-encoding": "aes128gcm", "content-type": "application/octet-stream", ttl: "600", urgency: "high" }, body: encrypt(sub, JSON.stringify({ title, body })) });
  console.log(r.status, await r.text());
}
