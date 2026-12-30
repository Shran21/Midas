//! What strangers may hold open on a listener the whole Internet reaches: connections from one
//! network, a request that never ends, a body that never arrives.

use std::{
    collections::HashMap,
    future::Future,
    io,
    net::IpAddr,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::Duration,
};

use axum::{body::Body, http::header};
use axum_server::{Address, accept::Accept};
use futures_util::StreamExt;
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};

/// Enough for an office behind one address, with several pages and terminals each.
const CONNECTIONS: usize = 256;
/// For the head of a request, and between two requests on one connection.
const HEAD: Duration = Duration::from_secs(20);
const BODY: Duration = Duration::from_secs(30);
/// The slowest upload that still counts as one.
const BYTES_PER_SECOND: u64 = 32 * 1024;
const MAX_ANNOUNCED: u64 = 64 << 20;

/// Whoever has one IPv6 address has the 2^64 around it as well.
pub fn network(source: IpAddr) -> String {
    match source.to_canonical() {
        IpAddr::V4(address) => address.to_string(),
        IpAddr::V6(address) => {
            let [a, b, c, d, ..] = address.segments();
            format!("{a:x}:{b:x}:{c:x}:{d:x}::/64")
        }
    }
}

type Open = Arc<Mutex<HashMap<String, usize>>>;

/// One connection of a network, given back on drop.
struct Place {
    open: Open,
    network: String,
}

impl Place {
    fn take(open: &Open, network: String, most: usize) -> Option<Self> {
        let mut counts = open.lock().unwrap_or_else(|e| e.into_inner());
        let count = counts.entry(network.clone()).or_default();
        if *count >= most {
            return None;
        }
        *count += 1;
        Some(Self {
            open: open.clone(),
            network,
        })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut counts = self.open.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = counts.get_mut(&self.network) {
            *count -= 1;
            if *count == 0 {
                counts.remove(&self.network);
            }
        }
    }
}

/// Turns further connections of a network away before they cost a TLS handshake.
#[derive(Clone)]
pub struct Limited<A> {
    inner: A,
    open: Open,
}

impl<A> Limited<A> {
    pub fn new(inner: A) -> Self {
        Self {
            inner,
            open: Open::default(),
        }
    }
}

pub struct Held<S> {
    stream: S,
    _place: Place,
}

impl<A, S> Accept<TcpStream, S> for Limited<A>
where
    A: Accept<TcpStream, S>,
    A::Future: Send + 'static,
{
    type Stream = Held<A::Stream>;
    type Service = A::Service;
    type Future = Pin<Box<dyn Future<Output = io::Result<(Self::Stream, Self::Service)>> + Send>>;

    fn accept(&self, stream: TcpStream, service: S) -> Self::Future {
        let place = stream
            .peer_addr()
            .map(|peer| Place::take(&self.open, network(peer.ip()), CONNECTIONS));
        match place {
            Ok(Some(place)) => {
                let accepted = self.inner.accept(stream, service);
                Box::pin(async move {
                    let (stream, service) = accepted.await?;
                    let held = Held {
                        stream,
                        _place: place,
                    };
                    Ok((held, service))
                })
            }
            Ok(None) => Box::pin(async { Err(io::ErrorKind::QuotaExceeded.into()) }),
            Err(error) => Box::pin(async { Err(error) }),
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Held<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Held<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(context, data)
    }
    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffers: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write_vectored(context, buffers)
    }
    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }
}

/// Without a timer of its own the library waits for the head of a request forever.
pub fn patient<A: Address, B>(server: &mut axum_server::Server<A, B>) {
    let timer = hyper_util::rt::TokioTimer::new;
    let builder = server.http_builder();
    builder.http1().timer(timer()).header_read_timeout(HEAD);
    builder
        .http2()
        .timer(timer())
        .keep_alive_interval(HEAD)
        .keep_alive_timeout(HEAD)
        .max_concurrent_streams(128);
}

/// Fails a body that takes longer than its announced size explains.
pub fn punctual(request: axum::extract::Request) -> axum::extract::Request {
    let announced = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok()?.parse().ok())
        .unwrap_or(0u64);
    let limit = BODY + Duration::from_secs(announced.min(MAX_ANNOUNCED) / BYTES_PER_SECOND);
    request.map(|body| within(body, limit))
}

fn within(body: Body, limit: Duration) -> Body {
    let until = tokio::time::Instant::now() + limit;
    let rest = Some(body.into_data_stream());
    Body::from_stream(futures_util::stream::unfold(rest, move |rest| async move {
        let mut rest = rest?;
        match tokio::time::timeout_at(until, rest.next()).await {
            Ok(Some(Ok(chunk))) => Some((Ok(chunk), Some(rest))),
            Ok(Some(Err(error))) => Some((Err(io::Error::other(error)), None)),
            Ok(None) => None,
            Err(_) => Some((Err(io::ErrorKind::TimedOut.into()), None)),
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_counts_as_one_and_gets_its_places_back() {
        let ip = |text: &str| network(text.parse().unwrap());
        assert_eq!(ip("2001:db8:1:2:3:4:5:6"), ip("2001:db8:1:2::1"));
        assert_ne!(ip("2001:db8:1:2::1"), ip("2001:db8:1:3::1"));
        assert_eq!(ip("::ffff:192.0.2.7"), "192.0.2.7");

        let open = Open::default();
        let first = Place::take(&open, "a".into(), 2).unwrap();
        let _second = Place::take(&open, "a".into(), 2).unwrap();
        assert!(Place::take(&open, "a".into(), 2).is_none());
        assert!(Place::take(&open, "b".into(), 2).is_some());
        drop(first);
        assert!(Place::take(&open, "a".into(), 2).is_some());
        assert_eq!(open.lock().unwrap().len(), 1, "nothing is kept for `b`");
    }

    #[tokio::test]
    async fn a_body_that_stops_coming_fails() {
        let chunks = |last: bool| {
            futures_util::stream::iter([Ok::<_, io::Error>("half")]).chain(
                futures_util::stream::once(async move {
                    if !last {
                        std::future::pending::<()>().await;
                    }
                    Ok("done")
                }),
            )
        };
        let limit = Duration::from_millis(50);
        let whole = axum::body::to_bytes(within(Body::from_stream(chunks(true)), limit), 100);
        assert_eq!(whole.await.unwrap(), "halfdone");
        let stuck = axum::body::to_bytes(within(Body::from_stream(chunks(false)), limit), 100);
        assert!(stuck.await.is_err());
    }
}
