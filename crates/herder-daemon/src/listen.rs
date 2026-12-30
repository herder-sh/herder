//! The TCP listeners the daemon and the hub accept connections on: one per configured
//! address, served by one accept loop.

use std::future::{Future, poll_fn};
use std::io;
use std::net::SocketAddr;
use std::task::Poll;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

/// How often an address that could not be assigned is tried again: a VPN such as Tailscale
/// comes and goes, and its address with it.
const RETRY: Duration = Duration::from_secs(30);

/// The listeners on the `listen` addresses: those bound, and those bound later, once an
/// address that could not be assigned can be.
pub(crate) struct Listeners {
    bound: Vec<TcpListener>,
    late: Option<mpsc::UnboundedReceiver<TcpListener>>,
    addresses: Vec<SocketAddr>,
}

impl Listeners {
    /// The addresses listened on, in the configured order: each bound listener's own, and
    /// each one still awaited as configured, since the daemon serves it once it can.
    pub(crate) fn addresses(&self) -> &[SocketAddr] {
        &self.addresses
    }
}

impl From<Vec<TcpListener>> for Listeners {
    fn from(bound: Vec<TcpListener>) -> Self {
        let addresses = bound
            .iter()
            .filter_map(|listener| listener.local_addr().ok())
            .collect();
        Self {
            bound,
            late: None,
            addresses,
        }
    }
}

/// Binds every one of `addresses`. One that cannot be assigned, on an interface that is not
/// up, is skipped and tried again every [`RETRY`], unless none can be bound at all; any other
/// failure, such as a port another daemon took, fails.
pub(crate) async fn bind(addresses: &[SocketAddr]) -> Result<Listeners> {
    let mut bound = Vec::with_capacity(addresses.len());
    let mut unassigned = Vec::new();
    let mut listened = Vec::with_capacity(addresses.len());
    for &address in addresses {
        match TcpListener::bind(address).await {
            Ok(listener) => {
                listened.push(listener.local_addr()?);
                bound.push(listener);
            }
            Err(err) if err.kind() == io::ErrorKind::AddrNotAvailable => {
                listened.push(address);
                unassigned.push((address, err));
            }
            Err(err) => return Err(err).with_context(|| format!("cannot listen on {address}")),
        }
    }
    if bound.is_empty() {
        if let Some((address, err)) = unassigned.into_iter().next() {
            return Err(err).with_context(|| format!("cannot listen on {address}"));
        }
        return Ok(Listeners::from(bound));
    }
    let late = (!unassigned.is_empty()).then(|| {
        let (late, receiver) = mpsc::unbounded_channel();
        for (address, err) in unassigned {
            warn!(
                %address,
                "not listening on this address until it can be assigned, trying again every {}s: {err}",
                RETRY.as_secs()
            );
            tokio::spawn(rebind(address, RETRY, late.clone(), |address| {
                TcpListener::bind(address)
            }));
        }
        receiver
    });
    Ok(Listeners {
        bound,
        late,
        addresses: listened,
    })
}

/// Tries `bind` on `address` every `every` until it binds, and hands the listener to `late`;
/// stops early once nothing accepts on `late` any more.
async fn rebind<B, F>(
    address: SocketAddr,
    every: Duration,
    late: mpsc::UnboundedSender<TcpListener>,
    mut bind: B,
) where
    B: FnMut(SocketAddr) -> F,
    F: Future<Output = io::Result<TcpListener>>,
{
    loop {
        tokio::select! {
            () = late.closed() => return,
            () = tokio::time::sleep(every) => {}
        }
        match bind(address).await {
            Ok(listener) => {
                info!(%address, "listening on this address now");
                let _ = late.send(listener);
                return;
            }
            Err(err) => debug!(%address, "cannot listen on this address yet: {err}"),
        }
    }
}

/// Binds `tunnel`, where `cloudflared` delivers tunneled connections, if there is one.
pub(crate) async fn bind_tunnel(tunnel: Option<SocketAddr>) -> Result<Option<TcpListener>> {
    let Some(address) = tunnel else {
        return Ok(None);
    };
    let listener = TcpListener::bind(address)
        .await
        .with_context(|| format!("cannot take tunneled clients on {address}"))?;
    if !address.ip().is_loopback() {
        warn!(
            %address,
            "`tunnel` is not a loopback address: whatever reaches it can claim any client              address, so allow only cloudflared to (see docs/hub-relay.md)"
        );
    }
    Ok(Some(listener))
}

/// Binds `bridge`, where the web app on this computer reaches the daemon's hub, if there is
/// one. A port another program or daemon took leaves the daemon without a bridge, not
/// stopped.
pub(crate) async fn bind_bridge(bridge: Option<SocketAddr>) -> Option<TcpListener> {
    let address = bridge?;
    match TcpListener::bind(address).await {
        Ok(listener) => Some(listener),
        Err(err) => {
            warn!(%address, "running without the bridge for the web app: {err}");
            None
        }
    }
}

/// The next connection on the tunnel listener; never ready without one.
pub(crate) async fn accept_tunneled(
    tunnel: Option<&TcpListener>,
) -> io::Result<(TcpStream, SocketAddr)> {
    match tunnel {
        Some(tunnel) => tunnel.accept().await,
        None => std::future::pending().await,
    }
}

/// Accepts listeners' connections in turn, so a busy one cannot starve the others.
#[derive(Default)]
pub(crate) struct Acceptor {
    next: usize,
}

impl Acceptor {
    /// The next connection on any of `listeners`, taking in the ones bound late as they
    /// come; cancel-safe, as `TcpListener::accept` is. Never ready when there are none.
    pub(crate) async fn accept(
        &mut self,
        listeners: &mut Listeners,
    ) -> io::Result<(TcpStream, SocketAddr)> {
        poll_fn(|cx| {
            if let Some(late) = &mut listeners.late {
                while let Poll::Ready(Some(listener)) = late.poll_recv(cx) {
                    listeners.bound.push(listener);
                }
            }
            let listeners = &listeners.bound;
            let count = listeners.len();
            for offset in 0..count {
                let index = (self.next + offset) % count;
                if let Poll::Ready(accepted) = listeners[index].poll_accept(cx) {
                    self.next = (index + 1) % count;
                    return Poll::Ready(accepted);
                }
            }
            Poll::Pending
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A port another program took leaves the daemon without a bridge, not stopped.
    #[tokio::test]
    async fn a_bridge_on_a_taken_port_is_none() {
        let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = taken.local_addr().unwrap();
        assert!(bind_bridge(Some(address)).await.is_none());
        assert!(bind_bridge(None).await.is_none());
        drop(taken);
        assert!(bind_bridge(Some(address)).await.is_some());
    }

    #[tokio::test]
    async fn connections_on_every_listener_are_accepted() {
        let mut listeners = bind(&["127.0.0.1:0".parse().unwrap(); 2]).await.unwrap();
        let addrs = listeners.addresses().to_vec();
        assert_ne!(addrs[0], addrs[1]);
        let mut acceptor = Acceptor::default();
        for addr in [addrs[1], addrs[0], addrs[1]] {
            let client = TcpStream::connect(addr).await.unwrap();
            let (_, peer) = acceptor.accept(&mut listeners).await.unwrap();
            assert_eq!(peer, client.local_addr().unwrap());
        }
    }

    #[tokio::test]
    async fn an_address_that_cannot_be_bound_is_named() {
        let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let taken = taken.local_addr().unwrap();
        let Err(err) = bind(&["127.0.0.1:0".parse().unwrap(), taken]).await else {
            panic!("a port in use was bound");
        };
        assert!(
            format!("{err:#}").contains(&format!("cannot listen on {taken}")),
            "{err:#}"
        );
    }

    /// TEST-NET-1: an address no interface here has, as a VPN's while it is off.
    const UNASSIGNED: &str = "192.0.2.1:0";

    /// An address no interface has leaves the daemon serving on the others, and still
    /// named, since it serves it once it can.
    #[tokio::test]
    async fn an_address_that_cannot_be_assigned_is_skipped() {
        let unassigned: SocketAddr = UNASSIGNED.parse().unwrap();
        let mut listeners = bind(&[unassigned, "127.0.0.1:0".parse().unwrap()])
            .await
            .unwrap();
        let addrs = listeners.addresses().to_vec();
        assert_eq!(addrs[0], unassigned);
        assert!(addrs[1].ip().is_loopback() && addrs[1].port() != 0);
        let client = TcpStream::connect(addrs[1]).await.unwrap();
        let (_, peer) = Acceptor::default().accept(&mut listeners).await.unwrap();
        assert_eq!(peer, client.local_addr().unwrap());
    }

    /// With no address bound there is nothing to serve on: the daemon fails, as before.
    #[tokio::test]
    async fn no_address_that_can_be_assigned_fails() {
        let Err(err) = bind(&[UNASSIGNED.parse().unwrap()]).await else {
            panic!("an unassigned address was bound");
        };
        assert!(
            format!("{err:#}").contains(&format!("cannot listen on {UNASSIGNED}")),
            "{err:#}"
        );
    }

    /// An address that can be assigned later is bound then, and served with the others.
    #[tokio::test]
    async fn an_address_assigned_later_is_served() {
        let (late, receiver) = mpsc::unbounded_channel();
        let mut listeners = Listeners {
            bound: Vec::new(),
            late: Some(receiver),
            addresses: Vec::new(),
        };
        let (bound, mut bound_at) = mpsc::unbounded_channel();
        let mut tries = 0;
        tokio::spawn(rebind(
            UNASSIGNED.parse().unwrap(),
            Duration::from_millis(10),
            late,
            move |_| {
                tries += 1;
                let bound = bound.clone();
                async move {
                    if tries < 3 {
                        return Err(io::ErrorKind::AddrNotAvailable.into());
                    }
                    let listener = TcpListener::bind("127.0.0.1:0").await?;
                    let _ = bound.send(listener.local_addr()?);
                    Ok(listener)
                }
            },
        ));
        let mut acceptor = Acceptor::default();
        let accepting = tokio::spawn(async move { acceptor.accept(&mut listeners).await });
        let addr = bound_at.recv().await.unwrap();
        let client = TcpStream::connect(addr).await.unwrap();
        let (_, peer) = accepting.await.unwrap().unwrap();
        assert_eq!(peer, client.local_addr().unwrap());
    }

    /// Once nothing accepts any more, an address that never comes up is not tried forever.
    #[tokio::test]
    async fn retrying_stops_with_the_server() {
        let (late, receiver) = mpsc::unbounded_channel();
        let retrying = tokio::spawn(rebind(
            UNASSIGNED.parse().unwrap(),
            Duration::from_millis(10),
            late,
            |_| async { Err(io::ErrorKind::AddrNotAvailable.into()) },
        ));
        drop(receiver);
        tokio::time::timeout(Duration::from_secs(5), retrying)
            .await
            .unwrap()
            .unwrap();
    }
}
