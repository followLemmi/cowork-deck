// PROTOTYPE (#717). `<daemon> --dir <dir> invite` on stdin, the page's address as the
// argument: an SVG of the link that pairs a phone. The code is in the fragment, which
// no server is sent.
const QR = require("/usr/share/nodejs/qrcode-terminal/vendor/QRCode"), L = require("/usr/share/nodejs/qrcode-terminal/vendor/QRCode/QRErrorCorrectLevel");
const ticket = require("node:fs").readFileSync(0, "utf8").match(/pair (\S+)/)[1];
const q = new QR(-1, L.L); q.addData(`${process.argv[2]}#${ticket}`); q.make();
const n = q.getModuleCount(); let d = "";
for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (q.isDark(y, x)) d += `M${x + 4} ${y + 4}h1v1h-1z`;
process.stdout.write(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${n + 8} ${n + 8}" width="560" shape-rendering="crispEdges"><path fill="#fff" d="M0 0h999v999H0z"/><path d="${d}"/></svg>`);
