#!/usr/bin/env python3
"""PROTOTYPE for #546. Two homes behind separate routers, on one machine.

    ./lab.py build            build the program and the image
    ./lab.py run [name ...]   run scenarios (all by default), logs go to .lab/
    ./lab.py down             remove every container and network of the lab

Networks (all made of containers, the machine's own network is not touched):

    host 10.231.1.10 -- router A --+
    probe 10.231.2.10 - router B --+-- "internet" 10.231.0.0/24 -- relays .10 .11
    (hotspot, 10.231.3.0) router C +
"""
import json, os, re, struct, subprocess, sys, time
HERE = os.path.dirname(os.path.abspath(__file__))
LAB = os.path.join(HERE, ".lab")
IMG, N = "iroh-link-lab", "ilab-"
NETS = {"wan": 0, "a": 1, "b": 2, "c": 3}
DELAY = {"a": 10, "b": 15, "c": 40}
R1, R2 = "https://10.231.0.10", "https://10.231.0.11"

def sh(*a, ok=False):
    r = subprocess.run(a, capture_output=True, text=True)
    if r.returncode and not ok:
        raise SystemExit(f"{' '.join(a)}\n{r.stdout}{r.stderr}")
    return r.stdout.strip()
d = lambda *a, **k: sh("docker", *a, **k)
inside = lambda c, cmd, **k: d("exec", N + c, "sh", "-c", cmd, **k)

def build():
    d("build", "-q", "-t", IMG, HERE); print("built")

def down():
    ids = d("ps", "-aq", "--filter", "label=ilab").split()
    if ids: d("rm", "-f", *ids)
    for n in NETS: d("network", "rm", N + n, ok=True)

def box(name, net, ip, cmd, *opts):
    d("run", "-d", "--name", N + name, "--label", "ilab", "--cap-add", "NET_ADMIN", "--memory", "512m",
      "--network", N + net, "--ip", ip, "-v", LAB + ":/lab", *opts, IMG, *cmd)

def iface(c, prefix):
    return inside(c, f"ip -o -4 addr | awk '/{re.escape(prefix)}/{{print $2}}'")

def router(x, nat="normal", udp=True):
    """nat: normal keeps the source port when it can, random gives every
    destination its own port, which is what defeats hole punching."""
    n = NETS[x]
    box("router-" + x, "wan", f"10.231.0.{100+n}", ["sleep", "infinity"], "--sysctl", "net.ipv4.ip_forward=1",
        "--sysctl", "net.netfilter.nf_conntrack_udp_timeout=30", "--sysctl", "net.netfilter.nf_conntrack_udp_timeout_stream=60")
    d("network", "connect", "--ip", f"10.231.{n}.2", N + x, N + "router-" + x)
    w, l = iface("router-" + x, "10.231.0."), iface("router-" + x, f"10.231.{n}.")
    rnd = " --random-fully" if nat == "random" else ""
    inside("router-" + x, f"""set -e
      ip route replace default via 10.231.0.1
      iptables -P FORWARD DROP; iptables -A INPUT -i {w} -m conntrack ! --ctstate ESTABLISHED,RELATED -j DROP
      {'' if udp else f'iptables -A FORWARD -i {l} -p udp -j DROP; iptables -A FORWARD -i {l} -p tcp ! --dport 443 -j DROP'}
      iptables -A FORWARD -i {l} -o {w} -j ACCEPT
      iptables -A FORWARD -i {w} -o {l} -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
      iptables -t nat -A POSTROUTING -o {w} -j MASQUERADE{rnd}
      tc qdisc add dev {w} root netem delay {DELAY[x]}ms rate 100mbit limit 2000""")

def relay(name, ip):
    box(name, "wan", ip, ["iroh-link", "relay"], "-e", f"RELAY_IP={ip}")
    inside(name, f"tc qdisc add dev {iface(name, '10.231.0.')} root netem delay 10ms")

def start(name, net, ip, args, *env):
    gw = ip.rsplit(".", 1)[0] + ".2"
    box(name, net, ip, ["sh", "-c", f"ip route replace default via {gw}; exec iroh-link {args}"],
        *[x for e in env for x in ("-e", e)])

log = lambda c: d("logs", N + c, ok=True)
def until(c, word, sec=30):
    for _ in range(sec * 5):
        if word in log(c): return
        time.sleep(.2)
    print(f"  ! {c}: no '{word}' in {sec} s\n" + log(c)[-1500:])
def mark(text):
    with open(LAB + "/marks", "a") as f: f.write(f"{int(time.time()*1000)} >>> {text}\n")

def setup(nat_a="normal", nat_b="normal", udp_b=True, relays=(R1,), public=False, same=False, paired=True, secs=20, env=(), url=None):
    down()
    os.makedirs(LAB, exist_ok=True)
    for f in ("marks",): open(f"{LAB}/{f}", "w").close()
    with open(LAB + "/slept", "wb") as f: f.write(struct.pack("q", 0))
    for n, i in NETS.items(): d("network", "create", "--label", "ilab", "--subnet", f"10.231.{i}.0/24", N + n)
    for i, r in enumerate(relays): relay(f"relay{i+1}", r[8:])
    router("a", nat_a); router("b", nat_b, udp_b)
    ids = {k: d("run", "--rm", "-v", LAB + ":/lab", IMG, "iroh-link", "key", f"/lab/{k}.key") for k in ("host", "probe")}
    allow(ids["probe"] if paired else "")
    for i in range(len(relays)): until(f"relay{i+1}", "relay-up")
    url = url or ("" if public else ",".join(relays))
    start("host", "a", "10.231.1.10", f"host /lab/host.key /lab/allowed {url}", *[e for e in env if "TOKEN" in e or "ASK" in e])
    until("host", "online")
    start("probe", "a" if same else "b", "10.231.1.11" if same else "10.231.2.10",
          f"probe /lab/probe.key {ids['host']} {url}", f"SECONDS_TOTAL={secs}", *env)
    return ids

def allow(text):
    # same inode: the host reads it through a bind mount
    with open(LAB + "/allowed", "w") as f: f.write(text + "\n")

def finish(name, secs=40):
    until("probe", "summary", secs)
    lines = log("probe").splitlines() + open(LAB + "/marks").read().splitlines() + ["%s   host: %s" % tuple(l.split(" ", 1)) for l in log("host").splitlines()]
    lines = sorted((l for l in lines if l[:13].isdigit()), key=lambda l: int(l[:13]))
    t0 = int(lines[0][:13])
    text = "\n".join(f"{(int(l[:13])-t0)/1000:8.2f}s {l[14:]}" for l in lines)
    open(f"{LAB}/{name}.log", "w").write(text + "\n")
    print(f"===== {name}\n{text}\n", flush=True)

def sleep_laptop(sec):
    mark(f"laptop asleep for {sec} s")
    d("pause", N + "probe"); time.sleep(sec)
    with open(LAB + "/slept", "r+b") as f: f.write(struct.pack("q", sec))
    d("unpause", N + "probe"); mark("awake")

PRE = "LD_PRELOAD=/usr/local/bin/clock.so"
Q = "QUICK_DETECT=1"
def direct():      setup(env=("BULK=1",)); finish("direct")
def hard_nat():    setup(nat_b="random"); finish("hard_nat")
def both_hard():   setup(nat_a="random", nat_b="random", env=("BULK=1",)); finish("both_hard")
def tcp_only():    setup(udp_b=False, env=("BULK=1",)); finish("tcp_only")
def same_lan():    setup(same=True); finish("same_lan")
def _sleep(name, sec, *env):
    setup(secs=sec + 60, env=(PRE, *env)); until("probe", "echo"); time.sleep(5); sleep_laptop(sec); finish(name, 80)
def sleep_10():    _sleep("sleep_10", 10)
def sleep_120():   _sleep("sleep_120", 120)
def sleep_120_q(): _sleep("sleep_120_q", 120, Q)
def _move(name, *env):
    setup(secs=50, env=env); router("c"); until("probe", "echo"); time.sleep(3)
    mark("moved to another network")
    d("network", "disconnect", N + "b", N + "probe"); d("network", "connect", "--ip", "10.231.3.10", N + "c", N + "probe")
    inside("probe", "ip route replace default via 10.231.3.2"); finish(name, 70)
def move():        _move("move")
def move_q():      _move("move_q", Q)
def _cut(name, *env):
    setup(secs=60, env=env); until("probe", "echo"); time.sleep(3)
    w = iface("router-b", "10.231.0."); mark("network lost for 20 s")
    inside("router-b", f"ip link set {w} down"); time.sleep(20)
    inside("router-b", f"ip link set {w} up; ip route replace default via 10.231.0.1"); mark("network back"); finish(name, 70)
def cut():         _cut("cut")
def cut_q():       _cut("cut_q", Q)
def relay_dies_direct():
    setup(secs=30); until("probe", "echo"); time.sleep(5); mark("relay gone"); d("kill", N + "relay1"); finish("relay_dies_direct")
def relay_dies_relayed():
    setup(nat_a="random", nat_b="random", relays=(R1, R2), secs=70, env=(Q,)); until("probe", "echo"); time.sleep(5)
    used = "relay1" if R1[8:] in [l for l in log("probe").splitlines() if " echo " in l][-1] else "relay2"
    mark(f"{used}, the one in use, gone"); d("kill", N + used); finish("relay_dies_relayed", 90)
def stranger():    setup(paired=False, secs=10); finish("stranger")
def revoke():
    setup(); until("probe", "echo"); mark("device removed from the list"); allow(""); finish("revoke")
def public():      setup(relays=(), public=True, env=("BULK=1",), secs=40); finish("public", 60)
def public_tcp():  setup(relays=(), public=True, udp_b=False, env=("BULK=1",), secs=25); finish("public_tcp")

def public_window():
    setup(relays=(), public=True, env=("BULK=1", "WINDOW_KIB=64"), secs=40); finish("public_window", 60)
def public_plain():
    setup(relays=(), public=True, secs=40); finish("public_plain", 60)

def _cloudflare(name, with_n0=True, token=None, **k):
    """CF_RELAY is the address of ../relay-worker once deployed, its token is in .token there."""
    token = token or open(os.path.join(HERE, "../relay-worker/.token")).read().strip()
    url = os.environ["CF_RELAY"] + (",https://euc1-1.relay.n0.iroh.link./" if with_n0 else "")
    setup(relays=(), url=url, secs=40, env=("BULK=1", f"RELAY_TOKEN={token}"), **k); finish(name, 60)
def cf():          _cloudflare("cf")
def cf_direct():
    token = open(os.path.join(HERE, "../relay-worker/.token")).read().strip()
    setup(url=os.environ["CF_RELAY"], secs=20, env=(f"ASK_ADDRESS={R1}", f"RELAY_TOKEN={token}")); finish("cf_direct")
def cf_tcp():      _cloudflare("cf_tcp", False, udp_b=False)
def cf_bad_token(): _cloudflare("cf_bad_token", False, token="wrong")

ALL = [direct, hard_nat, both_hard, tcp_only, same_lan, sleep_10, sleep_120, sleep_120_q, move, move_q, cut, cut_q,
       relay_dies_direct, relay_dies_relayed, stranger, revoke, public, public_tcp,
       public_window, public_plain, cf, cf_direct, cf_tcp, cf_bad_token]
if __name__ == "__main__":
    what = sys.argv[1:2]
    if what == ["build"]: build()
    elif what == ["down"]: down()
    elif what == ["run"]:
        try:
            for s in ALL:
                if (not sys.argv[2:] and not s.__name__.startswith('cf')) or s.__name__ in sys.argv[2:]: s()
        finally: down()
    else: print(__doc__)
