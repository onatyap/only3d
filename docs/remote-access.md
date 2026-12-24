# Reaching your printer when you're away

A Bambu printer in LAN mode answers only on its own network. only3d talks to it over four TCP
ports: 8883 (status and control), 990 (files and the print upload, which opens more ports for
the data), and the camera on 322 (X1 and H2 series) or 6000 (P1 and A1 series). Away from home
you need something that carries those connections to the printer. There are two ways, and
neither opens the printer to the internet.

`printer_status` with `reach: true` tells you where you stand: which ports answer, directly and through the
printer's remote route.

## 1. A VPN that routes to the printer (nothing to set in only3d)

If your VPN gives this computer a route to the printer's address, the printer keeps its
address and only3d works as it does at home: status, camera, uploads and prints. Any of these
will do:

- **Tailscale**: a device at home advertises the printer's address as a
  [subnet route](https://tailscale.com/kb/1019/subnets), for example
  `tailscale set --advertise-routes=192.168.1.20/32`, you approve the route in the admin
  console, and this computer accepts routes. An exit node alone doesn't reach devices on the
  home network; the subnet route does.
- **WireGuard** or your router's own VPN server, with the printer's address (or the home
  network) in the allowed addresses.
- **ZeroTier** with a managed route to the home network.

Allow every TCP port to the printer, not only the four above: the upload's data connections
use ports the printer picks.

Keep the printer's address fixed (a DHCP reservation), since the route names it.

## 2. A SOCKS5 proxy on a machine at home (the printer's remote route)

When only one machine at home can be reached, give the printer a remote route:

```
only3d call printer_add '{"name": "h2d", "via": "socks5://127.0.0.1:1055"}'
```

only3d tries the printer's own address first (for up to 3 seconds), and when it doesn't answer
sends every connection through the proxy: status, the upload with its data connections, and
the camera. The printer keeps its address, serial, access code and pinned certificate, so
nothing has to be edited when you leave or come back. `"via": "none"` removes the route.

Ways to get such a proxy:

- **SSH**: `ssh -N -D 1055 you@machine-at-home` opens one on `127.0.0.1:1055` for as long as
  it runs. The machine at home can be reached however you already reach it (a VPN address, a
  forwarded SSH port).
- **Tailscale in userspace mode** (a computer or container where Tailscale can't add a
  network interface): `tailscaled --tun=userspace-networking --socks5-server=localhost:1055`
  on this computer reaches the tailnet, subnet routes included, through that proxy.
- Any SOCKS5 server on the home network. A user name and password go in the address:
  `socks5://user:password@host:1080`. They are stored in `~/.only3d/printers.json`, readable
  only by you, and never shown.

The proxy resolves the printer's name or address, so use the address the printer has at home.

## What doesn't work

- **Forwarding single ports** (`ssh -L 8883:printer:8883`, a port forward on the router)
  carries status only. The upload opens data connections on other ports, and the camera's
  port 322 can't be opened locally without administrator rights. Use one of the two ways
  above.
- **Finding the printer** (`printer_discover`) listens for announcements on the local
  network, which no VPN carries. Add the printer while you're at home, or by its address.

## Starting prints from far away

Nothing changes in what a print needs: your approval in only3d, an idle printer and a clear
bed. Look at the bed with `printer_camera` before you start one from somewhere else.

## Other makers' printers

Moonraker, OctoPrint and PrusaLink printers are reached by their URL, so a VPN that routes to
it is all they need. The remote route is for Bambu printers.

## What was tested

The remote route was tested against only3d's own test servers (MQTT, FTPS with its data
connections, and a local port for the camera stream, all through a SOCKS5 proxy), not yet
against a real printer from another network. A routed VPN needs no only3d code at all, but
hasn't been tried with a real printer either.
