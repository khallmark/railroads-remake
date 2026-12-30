# Enhanced multiplayer preview

Two to four people can operate separate railroads on one map. The host can add AI opponents up to eleven companies in total, subject to available starting locations. Everyone needs their own installation of the same scenario and game data. Use matching Enhanced builds. Classic and the original game cannot join.

## Start a private match

Build from this branch with Rust 1.95 or later. The multiplayer feature is off by default.

```sh
cargo run --locked --release -p smr-game --features multiplayer -- --multiplayer
```

Omit the final `-- --multiplayer` to enter through the desktop menu. For test packages, set `SMR_MULTIPLAYER=1` when running the macOS, Windows or Linux packaging script. See [iPad setup](ipad.md) for Xcode.

1. Choose the same map and network mode on every device. Start with **Local network** on the same private IPv4 network. Allow local network access if prompted. After a denial, enable access in system privacy settings and reopen the lobby. Guest Wi-Fi may isolate clients.
2. On the host, choose the human and AI counts, then **Host game**. Select **Invite 2** to copy the invitation for that railroad. Share it privately with that person. Repeat for each additional human.
3. On each guest, copy the invitation and select **Paste invite & join**. Each invitation is good for ten minutes. The first client to claim one gets the seat. A new invitation replaces the previous unused one.
4. Everyone selects **Ready**. The game runs while any player has a tool open. Only the host can pause, change speed or save. Leaving as host ends the session.

**Internet** is experimental. It uses iroh's public relay infrastructure and may upgrade to a direct connection. Peers can learn network addresses. Use it with people you trust. LAN mode disables relay and address lookup. There is no server browser, account, port forwarding setup or transfer of game assets.

## Operate your railroad

- Use **New line** and choose two cities to build a pair of stations and connecting track. Select **Buy train**, then the two colored station squares. Confirm the purchase. The game chooses an available engine and cargo. A route needs compatible supply and demand.
- **Station**, **Connect**, **Extend**, **Junction**, **Demolish** and **Upgrade** edit your network. Junctions branch from a segment's midpoint. Use the bottom controls to zoom and pan. **Home** resets the camera.
- **Trains** cycles through your fleet for sales, upgrades, priority and paint. **Reroute** assigns two new stops. **Industries** selects a factory to build in a city or an existing industry to auction. Bid from the auction banner.
- **Ledger** shows your five latest transactions. **Shares** lets you permanently retire your company or trade at the displayed price. If the quote changes, try again. A takeover gives the buyer 30 unpaused seconds to merge or liquidate. The default is merger. Both firms are locked against overlapping trades during the decision. Eliminated players can watch. The last remaining company wins. At the scenario end year, the highest net worth among survivors wins, including ties. A scenario without an end year gets 100 years.

## Recover a match

The guest retries a dropped connection automatically. Keep the app open. The host recognizes the same endpoint for up to two minutes after a disconnect. If retries end or the app restarts, use a new seat invitation. A disconnected railroad keeps operating.

The host writes a checkpoint every 60 seconds during play. Use **Save** before leaving and wait for **Saved**. Checkpoints alternate between two files in `Documents/railroads-re-experimental/multiplayer`, grouped by map data and match. Choose the map and **Resume as host** to reopen its latest checkpoint. The previous copy of that same match is tried if loading fails. Reinvite all seats. Only actions in the checkpoint survive a host crash. The iPad host attempts to pause and save when it becomes inactive. The OS may suspend it first.

## Engineering notes and limits

- The match thread owns the only mutable game. It services bounded command batches between scheduled simulation steps. Normal speed is four steps per second. A session epoch, authenticated seat and increasing sequence identify requests. The host caches the last 128 replies per seat and validates ownership and prices on receipt.
- `smr-protocol` carries typed Postcard messages on one ordered QUIC stream per guest. `smr-net` owns iroh and Tokio. The game never accepts a save or mod from another player. A fingerprint checks terrain, layout and selected gameplay tables. It does not yet cover all mod effects. Check that the same mods are active.
- The dispatch board is a separate 2D interface. It uses a local relief image, shared track layout, company summaries and interpolated train positions. It has two-stop routes and automatic consists. Full 3D rendering, detailed schedule editing and terraforming updates to the relief image are pending.
- The host encodes each shared update once. Layout changes and resyncs resend the full layout. The frame cap is 8 MiB. Profile large maps before increasing limits. Live updates and command responses share a stream, so a large map transfer can delay a reply.
- Test on macOS and Windows in both host roles, then a physical iPad and Linux. The simulator test covers lobby entry and hosting. It cannot establish on-device networking, suspension or thermal behavior. Cross-platform play, impaired networks and a two-hour large-map soak remain release checks.

## Run the checks

```sh
# Capture the lobby without starting a listener. Requires game data.
cargo run --locked --release -p smr-game --features multiplayer -- --multiplayer --headless --size 1440x900 --shots 2 target/lobby
cargo test --locked -p smr-protocol -p smr-net
cargo test --locked --workspace --all-features
# Requires local US East game data. Includes two deliveries, concurrent takeovers and a scale exercise.
cargo test --locked -p smr-game --features multiplayer --lib multiplayer_ -- --ignored --nocapture
# Optional, contacts public relays with synthetic traffic and disables direct guest connections.
cargo test --locked -p smr-net relay_only -- --ignored
```

The scale exercise measures 400 simulated steps with four humans, seven AI and 100 purchased trains on US East. It reports host step plus encoding time and encoded bytes. These figures exclude rendering, transport overhead, device latency and actual human reaction time.
