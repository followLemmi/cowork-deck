# PROTOTYPE: two machines through iroh (#546)

Throwaway code. It answers one question: can two machines behind separate routers
share a live session with no VPN and no open ports? **Yes.** The conclusions are
in ADR-0023 and the measurements on #546.

## The lab

Needs only Docker and Python. Containers make two homes behind NAT routers, a
third network to move to, and relays. The machine's own network is not changed.

    ./lab.py build
    ./lab.py run              # every scenario, about 15 minutes
    ./lab.py run direct move  # some of them
    ./lab.py down

Logs go to `.lab/`. Scenarios named `public*` use n0's public relays.

## Two real machines

Copy the program out of the image, then on each machine create a key:

    docker run --rm -v "$PWD/.lab:/lab" iroh-link-lab cp /usr/local/bin/iroh-link /lab/
    ./iroh-link key device.key          # prints this device's id

On the first machine, with the second one's id in `allowed`:

    ./iroh-link host device.key allowed

On the second:

    SECONDS_TOTAL=60 QUICK_DETECT=1 ./iroh-link probe device.key <host-id>

The host serves a counter, not a shell, so nothing on it can be run. It does
publish the device's public key and relay address to n0's lookup service.

## Limits

- Sleep is a paused container with its monotonic clock held back, not a real
  suspend.
- Delays are set by the lab: 10 ms and 15 ms per home, 10 ms per relay.
- Not run on macOS.
