#![forbid(unsafe_code)]
//! Bounded, ordered QUIC links. The game owns the simulation and all seat decisions.
use anyhow::{Context, Result, ensure};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayMode,
    endpoint::{RecvStream, SendStream, presets},
};
use smr_protocol::*;
use std::{
    net::SocketAddr,
    sync::{Arc, mpsc},
    time::Duration,
};
use tokio::{
    sync::{Semaphore, mpsc as queue, oneshot},
    time::timeout,
};

pub type Identity = EndpointId;
pub type Packet = Arc<[u8]>;
pub type Token = [u8; 16];
const DEADLINE: Duration = Duration::from_secs(10);

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("Randomness unavailable"))?;
    Ok(bytes)
}

pub struct Peer {
    pub key: EndpointId,
    pub ticket: Token,
    pub input: mpsc::Receiver<Input>,
    sender: queue::Sender<Packet>,
}
impl Peer {
    pub fn send(&self, packet: Packet) -> bool {
        self.sender.try_send(packet).is_ok()
    }
}
struct Worker {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub struct Listener {
    pub incoming: mpsc::Receiver<Peer>,
    route: String,
    _worker: Worker,
}
impl Listener {
    pub fn invite(&self, ticket: Token) -> String {
        format!("{}|{:032x}", self.route, u128::from_be_bytes(ticket))
    }
}
pub struct Client {
    pub received: mpsc::Receiver<Output>,
    sender: queue::Sender<Input>,
    _worker: Worker,
}
impl Client {
    pub fn send(&self, msg: Input) -> bool {
        self.sender.try_send(msg).is_ok()
    }
}

async fn endpoint(internet: bool, hosting: bool) -> Result<Endpoint> {
    let mode = if internet { RelayMode::Default } else { RelayMode::Disabled };
    let builder = Endpoint::builder(presets::Minimal).relay_mode(mode).clear_address_lookup().alpns(vec![ALPN.to_vec()]);
    #[cfg(test)]
    let builder = if internet && !hosting { builder.clear_ip_transports() } else { builder };
    let ep = builder.bind().await?;
    if internet && hosting && timeout(Duration::from_secs(20), ep.online()).await.is_err() {
        #[cfg(test)]
        {
            use iroh::Watcher;
            eprintln!("Known relays: {}", ep.home_relay_status().get().len());
        }
        anyhow::bail!("Relay unavailable");
    }
    Ok(ep)
}

fn route(addr: EndpointAddr, internet: bool) -> Result<String> {
    let target = if internet {
        addr.relay_urls().next().context("Relay unavailable")?.to_string()
    } else {
        let addresses: Vec<_> = addr
            .ip_addrs()
            .filter(|a| matches!(a.ip(),std::net::IpAddr::V4(ip) if ip.is_private() || ip.is_link_local()))
            .take(8)
            .map(ToString::to_string)
            .collect();
        ensure!(!addresses.is_empty(), "No local IPv4 address. Connect to Wi-Fi or Ethernet.");
        addresses.join(",")
    };
    Ok(format!("{INVITE_VERSION}|{}|{}", addr.id, target))
}
fn parse(s: &str) -> Result<(EndpointAddr, Token, bool)> {
    ensure!(s.len() <= 512, "Invalid invitation");
    let mut parts = s.trim().split('|');
    ensure!(parts.next() == Some(INVITE_VERSION), "Copy an Enhanced invitation");
    let id: EndpointId = parts.next().context("Missing host")?.parse()?;
    let target = parts.next().context("Missing address")?;
    let ticket = parts.next().context("Missing invitation")?;
    ensure!(ticket.len() == 32 && parts.next().is_none(), "Invalid invitation");
    let token = u128::from_str_radix(ticket, 16)?.to_be_bytes();
    let addr = EndpointAddr::new(id);
    if !target.starts_with("https://") {
        let mut addr = addr;
        for ip in target.split(',') {
            let ip: SocketAddr = ip.parse()?;
            ensure!(
                ip.port() != 0 && matches!(ip.ip(),std::net::IpAddr::V4(ip) if ip.is_private() || ip.is_link_local() || ip.is_loopback()),
                "Invalid LAN address"
            );
            addr = addr.with_ip_addr(ip);
        }
        Ok((addr, token, false))
    } else {
        let relay = target.parse()?;
        ensure!(RelayMode::Default.relay_map().contains(&relay), "Unknown relay");
        Ok((addr.with_relay_url(relay), token, true))
    }
}

async fn put(send: &mut SendStream, bytes: &[u8]) -> Result<()> {
    send.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
    send.write_all(bytes).await?;
    Ok(())
}
async fn read(recv: &mut RecvStream, limit: usize) -> Result<Vec<u8>> {
    let mut len = [0; 4];
    recv.read_exact(&mut len).await?;
    let n = u32::from_be_bytes(len) as usize;
    ensure!(n > 0 && n <= limit, "Invalid frame size");
    let mut bytes = vec![0; n];
    timeout(DEADLINE, recv.read_exact(&mut bytes)).await??;
    Ok(bytes)
}

async fn serve(incoming: iroh::endpoint::Incoming, tx: mpsc::SyncSender<Peer>, manifest: Fingerprint) -> Result<()> {
    let (conn, mut send, mut recv, ticket) = timeout(DEADLINE, async {
        let conn = incoming.await?;
        let (mut send, mut recv) = conn.accept_bi().await?;
        let (ticket, remote): (Token, Fingerprint) = decode(&read(&mut recv, 64).await?, 64)?;
        if remote != manifest {
            put(&mut send, &encode(&Output::Refused("Scenario data mismatch".into()), MAX_FRAME)?).await?;
            send.finish()?;
            let _ = send.stopped().await;
            anyhow::bail!("Scenario mismatch")
        }
        Ok::<_, anyhow::Error>((conn, send, recv, ticket))
    })
    .await??;
    let (input_tx, input) = mpsc::sync_channel(64);
    let (sender, mut outgoing) = queue::channel(16);
    tx.try_send(Peer { key: conn.remote_id(), ticket, input, sender }).map_err(|_| anyhow::anyhow!("Lobby busy"))?;
    let reader = async {
        loop {
            let msg = decode(&read(&mut recv, MAX_INPUT).await?, MAX_INPUT)?;
            ensure!(input_tx.try_send(msg).is_ok(), "Too many commands");
        }
    };
    let writer = async {
        while let Some(packet) = outgoing.recv().await {
            timeout(DEADLINE, put(&mut send, &packet)).await??;
        }
        send.finish()?;
        let _ = timeout(DEADLINE, send.stopped()).await;
        Ok(())
    };
    tokio::select! {r=reader=>r,r=writer=>r}
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread().enable_all().build()?)
}

/// Call from the session thread. Dropping the listener cancels all connections.
pub fn listen(internet: bool, manifest: Fingerprint) -> Result<Listener> {
    let rt = runtime()?;
    let ep = rt.block_on(endpoint(internet, true))?;
    let route = route(ep.addr(), internet)?;

    let (tx, incoming) = mpsc::sync_channel(8);
    let (stop, mut done) = oneshot::channel();
    let thread = std::thread::Builder::new().name("railroads-listen".into()).spawn(move || {
        rt.block_on(async move {
            let slots = Arc::new(Semaphore::new(12));
            loop {
                tokio::select! {
                    _=&mut done=>break,
                    accepted=ep.accept()=>{
                        let Some(conn)=accepted else{break};
                        if let Ok(permit)=slots.clone().try_acquire_owned(){
                            let tx=tx.clone();
                            tokio::spawn(async move{
                                let _guard=permit;
                                let _=serve(conn,tx,manifest).await;
                            });
                        }
                    }
                }
            }
            ep.close().await;
        })
    })?;
    Ok(Listener { incoming, route, _worker: Worker { stop: Some(stop), thread: Some(thread) } })
}

pub fn connect(invite: &str, manifest: Fingerprint) -> Result<Client> {
    let (addr, ticket, internet) = parse(invite)?;
    let rt = runtime()?;
    let (tx, received) = mpsc::sync_channel(32);
    let (sender, mut requests) = queue::channel::<Input>(32);
    let (stop, mut done) = oneshot::channel();
    let thread = std::thread::Builder::new().name("railroads-join".into()).spawn(move || {
        rt.block_on(async move {
            let ep = tokio::select! {
                _=&mut done=>return,
                result=endpoint(internet,false)=>match result {
                    Ok(ep)=>ep,
                    Err(e)=>{let _=tx.try_send(Output::Refused(e.to_string()));return;}
                }
            };
            let work = async {
                // A second game on the same machine can use the socket's loopback route.
                let mut addr = addr;
                let local = ep.addr();
                let port = addr.ip_addrs().find(|a| local.ip_addrs().any(|b| a.ip() == b.ip())).map(|a| a.port());
                if let Some(port) = port {
                    addr = addr.with_ip_addr(([127, 0, 0, 1], port).into());
                }
                let mut attempts = 0;
                loop {
                    let session = async {
                        let conn = timeout(DEADLINE, ep.connect(addr.clone(), ALPN)).await??;
                        let (mut send, mut recv) = conn.open_bi().await?;
                        put(&mut send, &encode(&(ticket, manifest), 64)?).await?;
                        let reader = async {
                            loop {
                                let msg: Output = decode(&read(&mut recv, MAX_FRAME).await?, MAX_FRAME)?;
                                let rejected = matches!(msg, Output::Refused(_));
                                attempts = 0;
                                if tx.try_send(msg).is_err() || rejected {
                                    return Ok::<_, anyhow::Error>(());
                                }
                            }
                        };
                        let writer = async {
                            while let Some(msg) = requests.recv().await {
                                put(&mut send, &encode(&msg, MAX_INPUT)?).await?;
                            }
                            Ok(())
                        };
                        tokio::select! {r=reader=>r,r=writer=>r}
                    };
                    if session.await.is_ok() {
                        break;
                    }
                    attempts += 1;
                    ensure!(attempts <= 5, "Connection lost. Check the host and local network permission.");
                    while requests.try_recv().is_ok() {}
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                Ok::<_, anyhow::Error>(())
            };
            tokio::select! {
                _=&mut done=>{},
                res=work=>if let Err(e)=res{let _=tx.try_send(Output::Refused(e.to_string()));}
            }
            // Flush the QUIC close before the runtime exits so the host can reissue the seat.
            ep.close().await;
        })
    })?;
    Ok(Client { received, sender, _worker: Worker { stop: Some(stop), thread: Some(thread) } })
}

#[test]
fn loopback() {
    round_trip(false)
}

#[test]
#[ignore = "contacts public iroh relays with synthetic traffic"]
fn relay_only() {
    round_trip(true)
}

#[cfg(test)]
fn round_trip(internet: bool) {
    let server = listen(internet, [3; 32]).unwrap();
    let invite = server.invite(random().unwrap());
    let c = connect(&invite, [3; 32]).unwrap();
    let p = server.incoming.recv_timeout(DEADLINE).unwrap();
    assert!(p.send(encode(&Output::Welcome { seat: 1, next: 7 }, MAX_FRAME).unwrap().into()));
    assert_eq!(c.received.recv_timeout(DEADLINE).unwrap(), Output::Welcome { seat: 1, next: 7 });
    assert!(c.send(Input::Resync));
    assert_eq!(p.input.recv_timeout(DEADLINE).unwrap(), Input::Resync);
    let key = p.key;
    drop(p);
    let resumed = server.incoming.recv_timeout(DEADLINE).unwrap();
    assert_eq!(resumed.key, key);
    assert!(resumed.send(encode(&Output::Welcome { seat: 1, next: 8 }, MAX_FRAME).unwrap().into()));
    assert_eq!(c.received.recv_timeout(DEADLINE).unwrap(), Output::Welcome { seat: 1, next: 8 });
    drop(c);
    assert_eq!(resumed.input.recv_timeout(DEADLINE), Err(mpsc::RecvTimeoutError::Disconnected));
    let rejected = connect(&invite, [0; 32]).unwrap();
    assert!(matches!(rejected.received.recv_timeout(DEADLINE).unwrap(), Output::Refused(_)));
}
