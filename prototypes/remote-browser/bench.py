#!/usr/bin/env python3
"""Opens the client in WebKitGTK, the engine Tauri uses on Linux, on a private
display, and measures. ./bench.py [typing|scroll|video|shot ...]"""
import json, os, signal, subprocess, sys, time
os.environ.update(GDK_BACKEND="x11", DISPLAY=":98"); os.environ.pop("WAYLAND_DISPLAY", None)
X = subprocess.Popen(["Xvfb", ":98", "-screen", "0", "1400x950x24"], stderr=subprocess.DEVNULL); time.sleep(1)
import gi
gi.require_version("Gtk", "3.0"); gi.require_version("WebKit2", "4.1")
from gi.repository import Gtk, GLib, WebKit2
HERE = os.path.dirname(os.path.abspath(__file__)); os.makedirs(HERE + "/out", exist_ok=True)
srv = subprocess.Popen(["node", HERE + "/server.mjs"], env={**os.environ, "BENCH": "1", "TOKEN": "bench"}, stdout=subprocess.PIPE, stderr=open(HERE + "/out/server.log", "w"), text=True)
srv.stdout.readline()
signal.signal(signal.SIGTERM, signal.default_int_handler)
win = Gtk.Window(); win.set_default_size(1296, 860); view = WebKit2.WebView(); win.add(view)
s = view.get_settings()
import atexit
def quit():
    signal.signal(signal.SIGTERM, signal.SIG_IGN); srv.send_signal(signal.SIGTERM); time.sleep(.6); X.terminate()
atexit.register(quit)
fl = WebKit2.Settings.get_all_features()
for i in range(fl.get_length()):
    f = fl.get(i)
    if "codecs" in f.get_identifier().lower(): print("feature", f.get_identifier(), f.get_default_value(), flush=True)
win.show_all()
def spin(cond, sec=60):
    end = time.time() + sec
    while not cond() and time.time() < end:
        while Gtk.events_pending(): Gtk.main_iteration()
        time.sleep(.002)
def js(code, sec=90):
    got = []
    def done(v, r):
        try: got.append(v.call_async_javascript_function_finish(r).to_string())
        except Exception as e: got.append("ERR " + str(e))
    view.call_async_javascript_function(code, -1, None, None, None, None, done); spin(lambda: got, sec); return got[0] if got else "TIMEOUT"
def load(q):
    st = []; h = view.connect("load-changed", lambda v, e: e == WebKit2.LoadEvent.FINISHED and st.append(1))
    view.load_uri(f"http://127.0.0.1:4549/?k=bench&{q}"); spin(lambda: st); view.disconnect(h)
    t = time.time() + 1.5; spin(lambda: time.time() > t); js(open(HERE + "/bench.js").read() + ";window.bench=bench;return 1")
def shot(name):
    got = []; view.get_snapshot(WebKit2.SnapshotRegion.VISIBLE, WebKit2.SnapshotOptions.NONE, None, lambda v, r: got.append(v.get_snapshot_finish(r))); spin(lambda: got); got[0].write_to_png(f"{HERE}/out/{name}.png")
try:
    what = sys.argv[1:] or ["typing", "scroll", "video"]
    load("link=none"); print("engine", js("return JSON.stringify({ua:navigator.userAgent.slice(-40),video:typeof VideoDecoder})"), flush=True)
    for w in what:
        for link in os.environ.get("LINKS", "none lan direct relay slow").split():
            for codec in os.environ.get("CODECS", "jpeg video").split():
                load(f"link={link}&codec={codec}&dpr={os.environ.get('DPR','1')}")
                if w == "shot": shot(f"{link}-{codec}"); continue
                print(w, link, js(f"return JSON.stringify(await bench('{w}'))"), flush=True)
except KeyboardInterrupt: pass
