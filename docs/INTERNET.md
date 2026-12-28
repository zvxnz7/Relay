# Self-hosted internet connectivity

Relay uses an explicitly configured iroh relay for internet sessions. The
existing direct LAN or VPN address is tried first when supplied. The tunnel
can establish a direct path through NAT and fall back to the self-hosted relay
over HTTPS when a direct path is unavailable. The inner Relay connection still
checks the paired certificate and host-local permissions. The relay forwards
encrypted packets and can observe endpoint IDs, addresses, timing and volume.
No public relay or address lookup service is configured by default.

## Run a relay

The example in [deploy/relay](../deploy/relay) builds the upstream iroh-relay
1.7.0 server. It requires a public DNS name, a publicly trusted TLS certificate
and its private key. The server administrator must arrange certificate renewal
and network access. The example does not change firewall settings.

1. Copy `config.example.toml` to `config.toml` and replace the example URL
   with the certificate's HTTPS origin. Place the certificate chain and key
   in `tls/fullchain.pem` and `tls/privkey.pem`.
2. Create a private `.env` containing a long random `RELAY_ACCESS_TOKEN`.
   Share it with authorized operators through a trusted channel. The compose
   file passes it to the server as an access token.
3. Run `docker compose -f compose.yml up --build -d` from `deploy/relay`.
   The example publishes TCP 443, TCP 80 and UDP 7824. Review the ports and
   resource limits for your deployment. TCP 443 carries the fallback path.
4. Ensure the container's unprivileged user can read the certificate and key
   through the bind mount. Keep the key and token private. Rotate the token
   by updating the server and reconnecting clients.

The upstream [relay configuration](https://github.com/n0-computer/iroh/tree/main/iroh-relay)
documents additional limits and access controls. Docker deployment has not
been verified in the development environment.

## Pair and connect

1. On the host, open **Devices**, enter the relay URL and access token, then
   start the pairing service. Share the displayed pairing ticket through a
   trusted channel.
2. On the controller, open **Devices → Add an internet device**. Enter the
   same URL, token and ticket. On the host, create a private pairing invitation
   and paste it into **Pair with an invitation** on the controller. The
   six-digit comparison flow is also available.
3. On the host, open **Remote Desktop**, select the paired controller and
   enable self-hosted internet connectivity. Start sharing and copy the
   desktop connection ticket shown in the session.
4. On the controller, select the paired host in **Remote Desktop**, enable
   internet connectivity and enter the URL, token and desktop ticket.
   Leave the direct address empty if it is unreachable.

Tickets identify a route and contain network addresses. They do not grant
control. Hosts retain a private routing key for each listening port in the
local Relay data directory. With the same data directory, port and self-hosted
relay, a saved ticket can resolve the restarted host through the relay.
Tickets issued before routing keys were persisted must be shared once again.
Relay tokens are held in memory and are not saved as application settings.
Internet hosting must be enabled again after a restart. Background startup
restores only the LAN pairing listener.

## Headless Linux

Run `relay-agent --relay-url https://relay.example.com run` with
`RELAY_RELAY_TOKEN` set in the process environment. The agent prints the
pairing ticket. Use the normal local approval and management grant commands.
For a private X11 desktop use the same global option with `headless` and
`--peer` after pairing. The desktop ticket is printed when sharing starts.
The virtual display shares the agent account's filesystem and process access.
Restricted boot services cannot enable internet hosting.

## Verification limits

Local tests exercise encrypted inner QUIC through iroh and concurrent proxy
connections. They do not establish NAT traversal across independent networks
or validate the Docker deployment. Measure latency and throughput on the
intended networks before relying on a session. The video sender conservatively
adjusts its target after sustained RTT inflation. This is a heuristic and
does not estimate available bandwidth.
