//! The socket and both halves of its buffer stay on the Embassy task.
//! Requests contain addresses only while the lending guest thread sleeps.
use super::{COMMAND, Duration, Error, Request, Result, Stack, Vec, call, reply, with_timeout};
use crust_board::socket_wait::SocketWait;
use embassy_net::{Ipv4Address, dns::DnsQueryType, tcp::TcpSocket};

static TCP: SocketWait = SocketWait::new();

pub(super) enum Operation {
    Open {
        host: usize,
        len: usize,
        port: u16,
        timeout: u32,
    },
    Read(usize, usize, u32),
    Write(usize, usize, u32),
    Close,
}

/// The application serializes outbound exchanges. Never pass this token
/// back to the executor. It is only for the synchronous guest threads.
pub(crate) struct Tcp {
    timeout: u32,
}

impl Tcp {
    pub fn connect(host: &str, port: u16, timeout: u32) -> Result<Self> {
        call(Request::Socket(Operation::Open {
            host: host.as_ptr().addr(),
            len: host.len(),
            port,
            timeout,
        }))?;
        Ok(Self { timeout })
    }
    pub fn read(&mut self, bytes: &mut [u8]) -> Result<usize> {
        call(Request::Socket(Operation::Read(
            bytes.as_mut_ptr().addr(),
            bytes.len(),
            self.timeout,
        )))
    }
    pub fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        call(Request::Socket(Operation::Write(
            bytes.as_ptr().addr(),
            bytes.len(),
            self.timeout,
        )))
    }
}
impl Drop for Tcp {
    fn drop(&mut self) {
        let _ = call(Request::Socket(Operation::Close));
    }
}

pub(super) async fn resolve(stack: Stack<'_>, host: &str) -> Result<Ipv4Address> {
    if let Ok(address) = host.parse() {
        return Ok(address);
    }
    let result = stack
        .dns_query(host, DnsQueryType::A)
        .await
        .map_err(|_| Error::Network)?;
    match result.first() {
        Some(embassy_net::IpAddress::Ipv4(address)) => Ok(*address),
        _ => Err(Error::Network),
    }
}
async fn deadline<T, E>(
    ms: u32,
    operation: impl Future<Output = core::result::Result<T, E>>,
) -> Result<T> {
    with_timeout(Duration::from_millis(ms.into()), operation)
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Network)
}
pub(super) async fn handle(stack: Stack<'_>, op: Operation) -> Option<Request> {
    let Operation::Open {
        host,
        len,
        port,
        timeout,
    } = op
    else {
        reply(Err(Error::Closed));
        return None;
    };
    let mut buf = Vec::new();
    if buf.try_reserve_exact(8192).is_err() {
        reply(Err(Error::Memory));
        return None;
    }
    buf.resize(8192, 0);
    let (rx, tx) = buf.split_at_mut(6144);
    let mut socket = TcpSocket::new(stack, rx, tx);
    let start = async {
        // SAFETY: Tcp::connect lends host until the open reply below.
        let bytes = unsafe { core::slice::from_raw_parts(host as *const u8, len) };
        let host = core::str::from_utf8(bytes).map_err(|_| Error::Network)?;
        let addr = resolve(stack, host).await?;
        TCP.run(socket.connect((addr, port)))
            .await
            .map_err(|_| Error::Network)
    };
    if let Err(error) = deadline(timeout, start).await {
        reply(Err(error));
        return None;
    }
    reply(Ok(0));
    loop {
        match COMMAND.wait().await {
            Request::Socket(Operation::Read(ptr, len, ms)) => {
                // SAFETY: Tcp::read lends this writable range exclusively until reply.
                let bytes = unsafe { core::slice::from_raw_parts_mut(ptr as *mut u8, len) };
                reply(deadline(ms, TCP.run(socket.read(bytes))).await);
            }
            Request::Socket(Operation::Write(ptr, len, ms)) => {
                // SAFETY: Tcp::write retains its readable slice until reply.
                let bytes = unsafe { core::slice::from_raw_parts(ptr as *const u8, len) };
                reply(deadline(ms, TCP.run(socket.write(bytes))).await);
            }
            Request::Socket(Operation::Close) => {
                socket.close();
                let _ = deadline(500, TCP.run(socket.flush())).await;
                reply(Ok(0));
                return None;
            }
            Request::Socket(Operation::Open { .. }) => reply(Err(Error::Network)),
            other => return Some(other),
        }
    }
}
