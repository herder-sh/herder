//! The userspace TCP/IP stack inside a tunnel: a `smoltcp` interface whose packets are the
//! tunnel's, and its TCP sockets as tokio streams.
//!
//! The interface and its sockets sit behind one lock, shared by the tunnel's driver task and
//! the streams. A stream reads and writes its socket's buffers under the lock and pokes the
//! driver, which polls the interface: that moves the buffers' bytes into packets and the
//! packets' into the buffers, and wakes the streams waiting on them.

use std::collections::{HashMap, VecDeque};
use std::future::poll_fn;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{self, DeviceCapabilities, Medium};
use smoltcp::socket::tcp;
use smoltcp::time::Instant;
use smoltcp::wire::{
    HardwareAddress, IpAddress, IpCidr, IpEndpoint, IpProtocol, Ipv4Packet, Ipv6Packet, TcpPacket,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::Notify;

#[cfg(test)]
mod silence;

/// The largest IP packet inside the tunnel: WireGuard's default MTU, which fits a 1500-byte
/// path with WireGuard's and UDP's headers over IPv6.
pub(crate) const MTU: usize = 1420;

/// Bytes each TCP socket buffers each way.
const BUFFER: usize = 256 * 1024;

/// The first local port a connection from inside the tunnel uses.
const FIRST_PORT: u16 = 49152;

/// How long a connection inside a tunnel goes idle before it asks its peer whether it is
/// still there.
const PROBE: smoltcp::time::Duration = smoltcp::time::Duration::from_secs(5);

/// How long a connection inside a tunnel hears nothing from its peer, neither data, an
/// acknowledgement nor an answer to a probe, before it is taken for dead and reset: a tunnel
/// that went silent (its server gave the key's one peer to another device, its route is gone)
/// fails every connection in it within seconds, instead of leaving them open and empty.
const SILENCE: smoltcp::time::Duration = smoltcp::time::Duration::from_secs(15);

/// How long after a connection's first SYN another may still be a repeat of it: a device
/// gives a connection [`crate::client::CONNECT_TIMEOUT`] to open. One that starts again sooner after
/// connecting looks the same, and may have to dial again.
const REPEATS: smoltcp::time::Duration = smoltcp::time::Duration::from_secs(5);

/// The interface's packets in and out.
#[derive(Default)]
struct Queue {
    /// Packets from the tunnel, for the interface.
    rx: VecDeque<Vec<u8>>,
    /// Packets from the interface, for the tunnel.
    tx: VecDeque<Vec<u8>>,
}

impl phy::Device for Queue {
    type RxToken<'a> = Rx;
    type TxToken<'a> = Tx<'a>;

    fn receive(&mut self, _: Instant) -> Option<(Rx, Tx<'_>)> {
        let packet = self.rx.pop_front()?;
        Some((Rx(packet), Tx(&mut self.tx)))
    }

    fn transmit(&mut self, _: Instant) -> Option<Tx<'_>> {
        Some(Tx(&mut self.tx))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ip;
        caps.max_transmission_unit = MTU;
        caps
    }
}

struct Rx(Vec<u8>);

impl phy::RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}

struct Tx<'a>(&'a mut VecDeque<Vec<u8>>);

impl phy::TxToken for Tx<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut packet = vec![0; len];
        let result = f(&mut packet);
        self.0.push_back(packet);
        result
    }
}

/// The stack.
pub(crate) struct Net {
    iface: Interface,
    sockets: SocketSet<'static>,
    queue: Queue,
    /// When each connection last heard from its peer, or the stack last stood still if later.
    heard: HashMap<SocketHandle, Instant>,
    /// When the interface was last polled.
    polled: Instant,
    next_port: u16,
    /// Sockets whose stream is gone: removed once closed.
    dropped: Vec<SocketHandle>,
    /// Where an endpoint takes connections.
    listen: Option<SocketAddr>,
    /// Sockets a peer's SYN opened, until [`Shared::accepted`] gives them out.
    opened: Vec<SocketHandle>,
    /// Sockets a SYN opened in the last [`REPEATS`], and when.
    recent: Vec<(SocketHandle, Instant)>,
}

/// What the driver and the streams share.
pub(crate) struct Shared {
    net: Mutex<Net>,
    /// Tells the driver to poll the interface.
    pub(crate) poke: Notify,
}

impl Shared {
    /// A stack whose own addresses are `addresses`.
    pub(crate) fn new(addresses: &[IpCidr]) -> Arc<Self> {
        let mut queue = Queue::default();
        let mut iface = Interface::new(Config::new(HardwareAddress::Ip), &mut queue, now());
        iface.update_ip_addrs(|ips| {
            for address in addresses {
                // The interface holds a few addresses; a config with more uses the first.
                let _ = ips.push(*address);
            }
        });
        // Everything not on the tunnel's own addresses goes into the tunnel; the far end
        // routes it. A gateway on the interface's own address says that for an IP medium.
        if let Some(v4) = addresses.iter().find_map(|cidr| match cidr.address() {
            IpAddress::Ipv4(v4) => Some(v4),
            IpAddress::Ipv6(_) => None,
        }) {
            let _ = iface.routes_mut().add_default_ipv4_route(v4);
        }
        if let Some(v6) = addresses.iter().find_map(|cidr| match cidr.address() {
            IpAddress::Ipv6(v6) => Some(v6),
            IpAddress::Ipv4(_) => None,
        }) {
            let _ = iface.routes_mut().add_default_ipv6_route(v6);
        }
        Arc::new(Self {
            net: Mutex::new(Net {
                iface,
                sockets: SocketSet::new(Vec::new()),
                queue,
                heard: HashMap::new(),
                polled: now(),
                next_port: FIRST_PORT,
                dropped: Vec::new(),
                listen: None,
                opened: Vec::new(),
                recent: Vec::new(),
            }),
            poke: Notify::new(),
        })
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Net> {
        // Every change leaves the stack whole, so a poisoned lock holds a consistent one.
        self.net.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A TCP connection from inside the tunnel to `remote`, once established.
    pub(crate) async fn connect(self: &Arc<Self>, remote: SocketAddr) -> io::Result<TcpStream> {
        let handle = {
            let mut net = self.lock();
            let mut socket = new_socket();
            let port = net.port();
            let Net { iface, .. } = &mut *net;
            socket
                .connect(iface.context(), endpoint(remote), port)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err.to_string()))?;
            net.sockets.add(socket)
        };
        let stream = TcpStream {
            shared: Arc::clone(self),
            handle,
        };
        self.poke.notify_one();
        poll_fn(|cx| {
            let mut net = self.lock();
            let socket = net.sockets.get_mut::<tcp::Socket>(handle);
            match socket.state() {
                tcp::State::Established => Poll::Ready(Ok(())),
                tcp::State::Closed | tcp::State::TimeWait | tcp::State::Closing => {
                    Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::ConnectionRefused,
                        format!("{remote} refused the connection through the tunnel"),
                    )))
                }
                _ => {
                    socket.register_send_waker(cx.waker());
                    socket.register_recv_waker(cx.waker());
                    Poll::Pending
                }
            }
        })
        .await?;
        Ok(stream)
    }

    /// Takes connections to `local` from now on.
    pub(crate) fn listen(&self, local: SocketAddr) {
        self.lock().listen = Some(local);
    }

    /// The connections peers established since the last call, as streams, each with the
    /// address it comes from.
    pub(crate) fn accepted(self: &Arc<Self>) -> Vec<(TcpStream, SocketAddr)> {
        let mut net = self.lock();
        let opened = std::mem::take(&mut net.opened);
        let mut accepted = Vec::new();
        for handle in opened {
            let socket = net.sockets.get::<tcp::Socket>(handle);
            match (socket.state(), socket.remote_endpoint()) {
                (tcp::State::SynReceived, _) => net.opened.push(handle),
                // Its peer reset it, which has the socket listen again, or went silent.
                (tcp::State::Listen | tcp::State::Closed, _) | (_, None) => {
                    net.sockets.remove(handle);
                    net.heard.remove(&handle);
                }
                (_, Some(remote)) => accepted.push((
                    TcpStream {
                        shared: Arc::clone(self),
                        handle,
                    },
                    SocketAddr::new(IpAddr::from(remote.addr), remote.port),
                )),
            }
        }
        accepted
    }

    /// Aborts every connection with `peer`.
    pub(crate) fn abort_with(&self, peer: IpAddr) {
        let mut net = self.lock();
        for (_, socket) in net.sockets.iter_mut() {
            if let smoltcp::socket::Socket::Tcp(socket) = socket
                && socket
                    .remote_endpoint()
                    .is_some_and(|remote| IpAddr::from(remote.addr) == peer)
            {
                socket.abort();
            }
        }
        drop(net);
        self.poke.notify_one();
    }
}

impl Net {
    /// Takes in a packet from the tunnel.
    pub(crate) fn receive(&mut self, packet: Vec<u8>) {
        self.hear(&packet);
        let syn = self
            .listen
            .and_then(|listen| Some((endpoint(listen), syn_to(&packet, endpoint(listen))?)));
        let Some((listen, from)) = syn else {
            self.queue.rx.push_back(packet);
            return;
        };
        if self.repeated(listen, from) {
            return;
        }
        self.queue.rx.push_back(packet);
        // The socket listens for this one SYN. One left listening could take a SYN that its
        // sender repeats, as when the answer was lost, from the connection the first opened:
        // the stack gives a packet to the first socket that takes it, and the two sockets
        // would then answer for one connection until one resets it.
        let mut socket = new_socket();
        // A fresh socket with a port always listens.
        let _ = socket.listen(listen);
        let handle = self.sockets.add(socket);
        self.wake();
        let now = now();
        self.polled = now;
        self.iface.poll(now, &mut self.queue, &mut self.sockets);
        if self.sockets.get::<tcp::Socket>(handle).state() == tcp::State::Listen {
            self.sockets.remove(handle);
        } else {
            self.opened.push(handle);
            self.recent.retain(|(_, at)| now - *at < REPEATS);
            self.recent.push((handle, now));
        }
    }

    /// Whether a SYN between these two ends is one sent again for a connection it opened
    /// already, whose answer is sent again by itself. A connection open for longer than a SYN
    /// is repeated is one the peer lost, as when it started again and counts its ports from
    /// the first: it ends here, as the stack would ignore the SYN until it timed out.
    fn repeated(&mut self, local: IpEndpoint, remote: IpEndpoint) -> bool {
        let now = now();
        for (handle, socket) in self.sockets.iter_mut() {
            let smoltcp::socket::Socket::Tcp(socket) = socket;
            if socket.remote_endpoint() != Some(remote) || socket.local_endpoint() != Some(local) {
                continue;
            }
            let recent =
                |(opened, at): &(SocketHandle, Instant)| *opened == handle && now - *at < REPEATS;
            if socket.state() == tcp::State::SynReceived || self.recent.iter().any(recent) {
                return true;
            }
            // Wakes its stream; a closed socket without a peer sends no reset, which would
            // reach the peer's new connection.
            socket.abort();
            *socket = new_socket();
        }
        false
    }

    /// Notes that the connection `packet` belongs to hears from its peer, which gives it the
    /// whole of [`SILENCE`] again after a [`time_to_answer`] cut it short.
    fn hear(&mut self, packet: &[u8]) {
        let Some((from, to, segment)) = segment(packet) else {
            return;
        };
        let from = IpEndpoint::new(from, segment.src_port());
        let to = IpEndpoint::new(to, segment.dst_port());
        for (handle, socket) in self.sockets.iter_mut() {
            if let smoltcp::socket::Socket::Tcp(socket) = socket
                && socket.remote_endpoint() == Some(from)
                && socket.local_endpoint() == Some(to)
                // Its stream's end gave it a timeout of its own.
                && !self.dropped.contains(&handle)
            {
                self.heard.insert(handle, now());
                socket.set_timeout(Some(SILENCE));
            }
        }
    }

    /// Starts counting connections' silence again if the stack stood still meanwhile, as in an
    /// app the system suspended: their peers were not asked, so that says nothing.
    fn wake(&mut self) {
        let now = now();
        if now - self.polled < PROBE {
            return;
        }
        self.polled = now;
        for (handle, socket) in self.sockets.iter_mut() {
            if let smoltcp::socket::Socket::Tcp(socket) = socket
                && let Some(heard) = self.heard.get_mut(&handle)
                && !self.dropped.contains(&handle)
            {
                *heard = now;
                socket.set_timeout(Some(SILENCE));
            }
        }
    }

    /// Polls the interface: the packets for the tunnel, and how soon to poll again at the
    /// latest.
    pub(crate) fn poll(&mut self) -> (Vec<Vec<u8>>, Option<Duration>) {
        self.wake();
        let now = now();
        self.polled = now;
        let Net {
            iface,
            sockets,
            queue,
            heard,
            dropped,
            ..
        } = self;
        iface.poll(now, queue, sockets);
        dropped.retain(|handle| {
            let state = sockets.get::<tcp::Socket>(*handle).state();
            let gone = matches!(state, tcp::State::Closed | tcp::State::TimeWait);
            if gone {
                sockets.remove(*handle);
                heard.remove(handle);
            }
            !gone
        });
        let delay = iface
            .poll_delay(now, sockets)
            .map(|delay| Duration::from_micros(delay.total_micros()));
        (queue.tx.drain(..).collect(), delay)
    }

    /// How many connections are open or closing.
    pub(crate) fn connections(&self) -> usize {
        self.sockets.iter().count() - self.dropped.len()
    }

    fn port(&mut self) -> u16 {
        let port = self.next_port;
        self.next_port = self.next_port.checked_add(1).unwrap_or(FIRST_PORT);
        port
    }
}

fn new_socket() -> tcp::Socket<'static> {
    let mut socket = tcp::Socket::new(
        tcp::SocketBuffer::new(vec![0; BUFFER]),
        tcp::SocketBuffer::new(vec![0; BUFFER]),
    );
    // Each write goes out as written: the TLS inside decides what to batch.
    socket.set_nagle_enabled(false);
    // Without it a loss makes the socket send its whole window again at once, which on a
    // path that just lost a datagram loses more, and each loss doubles the wait.
    socket.set_congestion_control(tcp::CongestionControl::Cubic);
    socket.set_keep_alive(Some(PROBE));
    socket.set_timeout(Some(SILENCE));
    socket
}

/// Where `packet` comes from, if it is a SYN that opens a connection to `listen`.
fn syn_to(packet: &[u8], listen: IpEndpoint) -> Option<IpEndpoint> {
    let (from, to, segment) = segment(packet)?;
    let to = IpEndpoint::new(to, segment.dst_port());
    (segment.syn() && !segment.ack() && to == listen)
        .then(|| IpEndpoint::new(from, segment.src_port()))
}

/// The TCP segment in `packet`, with the addresses it is from and to.
pub(crate) fn segment(packet: &[u8]) -> Option<(IpAddress, IpAddress, TcpPacket<&[u8]>)> {
    let (from, to, payload) = match packet.first().map(|byte| byte >> 4) {
        Some(4) => {
            let ip = Ipv4Packet::new_checked(packet).ok()?;
            let tcp = ip.next_header() == IpProtocol::Tcp;
            let ends = (ip.src_addr().into(), ip.dst_addr().into());
            (ends.0, ends.1, tcp.then(|| ip.payload())?)
        }
        Some(6) => {
            let ip = Ipv6Packet::new_checked(packet).ok()?;
            let tcp = ip.next_header() == IpProtocol::Tcp;
            let ends = (ip.src_addr().into(), ip.dst_addr().into());
            (ends.0, ends.1, tcp.then(|| ip.payload())?)
        }
        _ => return None,
    };
    Some((from, to, TcpPacket::new_checked(payload).ok()?))
}

/// How long the peer of a connection that last heard from it at `heard` gets to answer a
/// write that finds nothing else unanswered. smoltcp counts [`SILENCE`] anew from such a
/// write, though the tunnel may have been silent for most of it already: the write gets what
/// is left, and no less than the last probe does.
fn time_to_answer(heard: Instant) -> smoltcp::time::Duration {
    let silent = now() - heard;
    // Not `-`, which panics below zero.
    let left = SILENCE.total_micros().saturating_sub(silent.total_micros());
    smoltcp::time::Duration::from_micros(left).max(PROBE)
}

fn endpoint(address: SocketAddr) -> IpEndpoint {
    IpEndpoint::new(IpAddress::from(address.ip()), address.port())
}

/// Now, by the clock smoltcp's timers run on: tokio's, so a paused test clock pauses them.
fn now() -> Instant {
    static START: std::sync::OnceLock<tokio::time::Instant> = std::sync::OnceLock::new();
    let start = *START.get_or_init(tokio::time::Instant::now);
    let elapsed = tokio::time::Instant::now().saturating_duration_since(start);
    Instant::from_micros(i64::try_from(elapsed.as_micros()).unwrap_or(i64::MAX))
}

/// A TCP connection inside a tunnel.
pub struct TcpStream {
    shared: Arc<Shared>,
    handle: SocketHandle,
}

impl TcpStream {
    /// The connection's own address inside the tunnel, port included: smoltcp keeps it end to
    /// end, so it is the peer address the far end sees. `None` once the connection closed.
    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.socket(|socket| socket.local_endpoint())
            .map(|local| SocketAddr::new(IpAddr::from(local.addr), local.port))
    }

    fn socket<R>(&self, f: impl FnOnce(&mut tcp::Socket<'static>) -> R) -> R {
        self.socket_heard(|socket, _| f(socket))
    }

    /// As [`Self::socket`], with when the connection last heard from its peer.
    fn socket_heard<R>(
        &self,
        f: impl FnOnce(&mut tcp::Socket<'static>, Option<Instant>) -> R,
    ) -> R {
        let mut net = self.shared.lock();
        net.wake();
        let heard = net.heard.get(&self.handle).copied();
        let result = f(net.sockets.get_mut::<tcp::Socket>(self.handle), heard);
        drop(net);
        self.shared.poke.notify_one();
        result
    }
}

impl AsyncRead for TcpStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.socket(|socket| {
            if socket.can_recv() {
                let read = socket
                    .recv_slice(buf.initialize_unfilled())
                    .map_err(|err| io::Error::other(err.to_string()))?;
                buf.advance(read);
                return Poll::Ready(Ok(()));
            }
            if !socket.may_recv() {
                return match socket.state() {
                    // A reset, or the tunnel's timeout, rather than a FIN.
                    tcp::State::Closed => Poll::Ready(Err(io::ErrorKind::ConnectionReset.into())),
                    _ => Poll::Ready(Ok(())),
                };
            }
            socket.register_recv_waker(cx.waker());
            Poll::Pending
        })
    }
}

impl AsyncWrite for TcpStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.socket_heard(|socket, heard| {
            if !socket.may_send() {
                return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
            }
            if socket.can_send() {
                let first = socket.send_queue() == 0;
                let sent = socket
                    .send_slice(buf)
                    .map_err(|err| io::Error::other(err.to_string()))?;
                if let Some(heard) = heard.filter(|_| first && sent > 0) {
                    socket.set_timeout(Some(time_to_answer(heard)));
                }
                return Poll::Ready(Ok(sent));
            }
            socket.register_send_waker(cx.waker());
            Poll::Pending
        })
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        // The driver sends what is buffered as soon as it is poked, which every write does.
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.socket(tcp::Socket::close);
        Poll::Ready(Ok(()))
    }
}

impl Drop for TcpStream {
    fn drop(&mut self) {
        let mut net = self.shared.lock();
        let socket = net.sockets.get_mut::<tcp::Socket>(self.handle);
        socket.close();
        // A far end that never answers the FIN does not keep the socket.
        socket.set_timeout(Some(smoltcp::time::Duration::from_secs(10)));
        net.dropped.push(self.handle);
        drop(net);
        self.shared.poke.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    const DEVICE: std::net::Ipv4Addr = std::net::Ipv4Addr::new(10, 0, 0, 2);
    const SERVER: std::net::Ipv4Addr = std::net::Ipv4Addr::new(10, 0, 0, 1);

    fn stack(address: std::net::Ipv4Addr) -> Arc<Shared> {
        Shared::new(&[IpCidr::new(address.into(), 24)])
    }

    /// Hands every packet of one stack to the other until neither has any, and gives what the
    /// server took. The server's answers are lost while `lost`.
    fn exchange(device: &Shared, server: &Arc<Shared>, lost: bool) -> Vec<TcpStream> {
        let mut taken = Vec::new();
        loop {
            let (up, _) = device.lock().poll();
            let (mut quiet, mut down) = (up.is_empty(), Vec::new());
            for packet in up {
                server.lock().receive(packet);
                down.extend(server.lock().poll().0);
                taken.extend(server.accepted().into_iter().map(|(stream, _)| stream));
            }
            down.extend(server.lock().poll().0);
            quiet &= down.is_empty();
            for packet in down.into_iter().filter(|_| !lost) {
                device.lock().receive(packet);
            }
            if quiet {
                return taken;
            }
        }
    }

    /// The device opens a connection whose first answer is lost: both its ends, however many
    /// the server took it for.
    async fn opened_past_a_loss(
        device: &Arc<Shared>,
        server: &Arc<Shared>,
        remote: SocketAddr,
    ) -> (TcpStream, Vec<TcpStream>) {
        let connecting = tokio::spawn({
            let device = Arc::clone(device);
            async move { device.connect(remote).await }
        });
        tokio::task::yield_now().await;
        let mut taken = exchange(device, server, true);
        while !connecting.is_finished() {
            tokio::time::advance(Duration::from_millis(100)).await;
            taken.extend(exchange(device, server, false));
            tokio::task::yield_now().await;
        }
        (connecting.await.unwrap().unwrap(), taken)
    }

    #[tokio::test(start_paused = true)]
    async fn a_syn_sent_again_after_an_earlier_connection_ended_opens_one_connection() {
        let (device, server) = (stack(DEVICE), stack(SERVER));
        let remote = SocketAddr::new(SERVER.into(), 7447);
        server.listen(remote);

        // An earlier connection leaves its place in the server's stack free.
        let (near, far) = opened_past_a_loss(&device, &server, remote).await;
        assert_eq!(far.len(), 1);
        drop((near, far));
        exchange(&device, &server, false);

        let (mut near, mut far) = opened_past_a_loss(&device, &server, remote).await;
        assert_eq!(far.len(), 1, "one connection was taken for several");
        let mut far = far.remove(0);
        near.write_all(b"hello").await.unwrap();
        // Long enough for a second half-open connection to answer, too.
        for _ in 0..50 {
            tokio::time::advance(Duration::from_millis(100)).await;
            assert!(exchange(&device, &server, false).is_empty());
        }
        let mut said = [0; 5];
        far.read_exact(&mut said).await.unwrap();
        assert_eq!(&said, b"hello");
        far.write_all(b"there").await.unwrap();
        exchange(&device, &server, false);
        near.read_exact(&mut said).await.unwrap();
        assert_eq!(&said, b"there");
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_that_started_again_connects_from_the_port_of_a_connection_it_lost() {
        let server = stack(SERVER);
        let remote = SocketAddr::new(SERVER.into(), 7447);
        server.listen(remote);
        let (_lost, mut far) = opened_past_a_loss(&stack(DEVICE), &server, remote).await;
        assert_eq!(far.len(), 1);

        // Later than the first connection's SYN could still be repeated.
        tokio::time::advance(Duration::from_secs(6)).await;
        // A new stack starts at the same port, and the server still has the old connection.
        let started = tokio::time::Instant::now();
        let (_near, again) = opened_past_a_loss(&stack(DEVICE), &server, remote).await;
        assert_eq!(again.len(), 1);
        assert!(started.elapsed() < crate::client::CONNECT_TIMEOUT);
        let ended = far[0].read(&mut [0; 1]).await.unwrap_err();
        assert_eq!(ended.kind(), io::ErrorKind::ConnectionReset);
    }

    /// The device starts a connection: its end, and the SYN it sends.
    fn syn(from: &Arc<Shared>, remote: SocketAddr) -> (TcpStream, Vec<u8>) {
        let mut net = from.lock();
        let mut socket = new_socket();
        let port = net.port();
        let Net { iface, .. } = &mut *net;
        socket
            .connect(iface.context(), endpoint(remote), port)
            .unwrap();
        let handle = net.sockets.add(socket);
        let sent = net.poll().0.remove(0);
        drop(net);
        let shared = Arc::clone(from);
        (TcpStream { shared, handle }, sent)
    }

    #[tokio::test(start_paused = true)]
    async fn a_syn_that_arrives_again_once_the_connection_is_open_leaves_it_open() {
        let (device, server) = (stack(DEVICE), stack(SERVER));
        let remote = SocketAddr::new(SERVER.into(), 7447);
        server.listen(remote);
        let (mut near, first) = syn(&device, remote);
        server.lock().receive(first.clone());
        for packet in server.lock().poll().0 {
            device.lock().receive(packet);
        }
        let mut far = exchange(&device, &server, false);
        assert_eq!(far.len(), 1);

        server.lock().receive(first);
        assert!(exchange(&device, &server, false).is_empty());
        near.write_all(b"hello").await.unwrap();
        exchange(&device, &server, false);
        let mut said = [0; 5];
        far[0].read_exact(&mut said).await.unwrap();
        assert_eq!(&said, b"hello");
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_reset_while_it_opens_does_not_take_another_ones_syn() {
        let (device, server) = (stack(DEVICE), stack(SERVER));
        let remote = SocketAddr::new(SERVER.into(), 7447);
        server.listen(remote);
        let (gone, first) = syn(&device, remote);
        let (_near, second) = syn(&device, remote);
        for packet in [first, second.clone()] {
            server.lock().receive(packet);
        }
        // The device forgot the first: it resets it, and repeats the second's SYN, in one
        // burst.
        device.lock().sockets.remove(gone.handle);
        std::mem::forget(gone);
        let answers = server.lock().poll().0;
        device.lock().receive(answers[0].clone());
        for reset in device.lock().poll().0 {
            server.lock().receive(reset);
        }
        server.lock().receive(second);
        server.lock().poll();
        assert!(server.accepted().is_empty());
        assert_eq!(server.lock().connections(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_opened_after_the_stack_was_suspended_does_not_end_the_others() {
        let (device, server) = (stack(DEVICE), stack(SERVER));
        let remote = SocketAddr::new(SERVER.into(), 7447);
        server.listen(remote);
        let (_near, mut far) = opened_past_a_loss(&device, &server, remote).await;
        // A write late in a silence gets a short limit.
        for _ in 0..12 {
            tokio::time::advance(Duration::from_secs(1)).await;
            server.lock().poll();
        }
        far[0].write_all(b"ping").await.unwrap();
        server.lock().poll();
        // The stack stands still past it, and first hears another device connect.
        tokio::time::advance(Duration::from_secs(7)).await;
        let other = stack(std::net::Ipv4Addr::new(10, 0, 0, 3));
        let (_other, first) = syn(&other, remote);
        server.lock().receive(first);
        assert_eq!(server.lock().connections(), 2);
        let state = far[0].socket(|socket| socket.state());
        assert_eq!(state, tcp::State::Established);
    }
}
