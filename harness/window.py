"""Shots of the new window in the engine the app has on Linux, over invented data.

    npm run dev
    GDK_BACKEND=x11 GDK_SCALE=2 xvfb-run -a -s "-screen 0 2400x1600x24" \\
      python3 harness/window.py "http://localhost:1420/next.html?jira&goal" out overview= work="press('Work')"

Each `name=js;;js` runs its steps a moment apart and then writes `out-<name>.png`.
`press` presses the button with that text or label. What follows `next.html` is in
`src/next/fake-host.ts`. Needs PyGObject with WebKitGTK 4.1, Pillow and Xvfb.
"""
import sys, gi, os
gi.require_version('Gtk','3.0'); gi.require_version('WebKit2','4.1')
from gi.repository import Gtk, WebKit2, GLib
from PIL import ImageGrab
url,pre,*steps=sys.argv[1:]
w=Gtk.Window(); w.set_decorated(False); w.set_default_size(int(os.environ.get('W',1200)),800); v=WebKit2.WebView.new_with_context(WebKit2.WebContext.new_ephemeral())
s=v.get_settings(); s.set_hardware_acceleration_policy(WebKit2.HardwareAccelerationPolicy.ALWAYS); s.set_enable_write_console_messages_to_stdout(True)
w.add(v); w.show_all(); w.move(0,0); v.load_uri(url)
PRESS="window.press=(t)=>{const b=[...document.querySelectorAll('button')];(b.find(e=>e.textContent===t||e.getAttribute('aria-label')===t)||b.find(e=>e.textContent.includes(t))).click()}"
def nxt():
    if not steps: Gtk.main_quit(); return False
    n,js=steps.pop(0).split('=',1); parts=[PRESS,*js.split(';;')]
    def go():
        if parts:
            v.evaluate_javascript(parts.pop(0),-1,None,None,None,None); return True
        ImageGrab.grab(xdisplay=os.environ['DISPLAY']).save(f'{pre}-{n}.png'); nxt(); return False
    GLib.timeout_add(350,go); return False
GLib.timeout_add(3500,nxt); GLib.timeout_add_seconds(50,Gtk.main_quit); Gtk.main()
