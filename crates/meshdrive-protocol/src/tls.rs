//! Shared server transport. Pending handshakes belong to the listener.
use futures_util::{StreamExt, stream::FuturesUnordered};
use std::{
    fs::OpenOptions,
    io::{self, Read},
    net::SocketAddr,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpListener,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        self,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    },
};
use zeroize::Zeroizing;

/// Server certificate chain and PKCS#8 private key paths.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    /// PEM chain with leaf first.
    pub certificate: PathBuf,
    /// Owner-only PEM key.
    pub private_key: PathBuf,
}

fn invalid() -> io::Error {
    io::Error::other("invalid protected file or TLS identity")
}

/// Read a bounded owner-only regular file through the checked descriptor.
pub fn private_file(path: &Path, max: u64) -> io::Result<Zeroizing<Vec<u8>>> {
    let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags.bits() as i32)
        .open(path)?;
    let m = file.metadata()?;
    if !m.is_file()
        || m.nlink() != 1
        || m.uid() != rustix::process::geteuid().as_raw()
        || !matches!(m.mode() & 0o7777, 0o400 | 0o600)
        || m.len() == 0
        || m.len() > max
    {
        return Err(invalid());
    }
    let mut data = Zeroizing::new(vec![0; usize::try_from(m.len()).map_err(|_| invalid())?]);
    let mut reader = file;
    reader.read_exact(&mut data)?;
    if reader.read(&mut [0])? != 0 {
        return Err(invalid());
    }
    Ok(data)
}

/// Optional only in explicit development mode.
#[derive(Clone)]
pub struct Server(Option<TlsAcceptor>);
impl Server {
    /// Load before opening a network listener.
    pub fn load(identity: Option<&Identity>) -> io::Result<Self> {
        let Some(identity) = identity else {
            return Ok(Self(None));
        };
        let key = private_file(&identity.private_key, 65536)?;
        let key = PrivateKeyDer::from_pem_slice(&key).map_err(|_| invalid())?;
        let chain = CertificateDer::pem_file_iter(&identity.certificate)
            .map_err(|_| invalid())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| invalid())?;
        let config =
            rustls::ServerConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
                .with_no_client_auth()
                .with_single_cert(chain, key)
                .map_err(|_| invalid())?;
        Ok(Self(Some(TlsAcceptor::from(Arc::new(config)))))
    }
    /// Wrap the bound socket without starting detached tasks.
    pub fn listen(
        &self,
        socket: TcpListener,
    ) -> impl axum::serve::Listener<Addr = SocketAddr> + use<> {
        Listener {
            socket,
            tls: self.0.clone(),
            pending: FuturesUnordered::new(),
        }
    }
}
trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}
type Accepted = (Box<dyn Stream>, SocketAddr);
type Handshake = Pin<Box<dyn Future<Output = Option<Accepted>> + Send>>;
struct Listener {
    socket: TcpListener,
    tls: Option<TlsAcceptor>,
    pending: FuturesUnordered<Handshake>,
}
impl axum::serve::Listener for Listener {
    type Io = Box<dyn Stream>;
    type Addr = SocketAddr;
    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }
    async fn accept(&mut self) -> Accepted {
        loop {
            tokio::select! {
            Some(done)=self.pending.next(),if !self.pending.is_empty()=>if let Some(pair)=done{return pair},
            (tcp,addr)=axum::serve::Listener::accept(&mut self.socket),if self.pending.len()<32=>{
            let Some(acceptor)=self.tls.clone() else{return (Box::new(tcp),addr)};
            self.pending.push(Box::pin(async move{
            let socket=tokio::time::timeout(Duration::from_secs(5),acceptor.accept(tcp)).await.ok()?.ok()?;
            Some((Box::new(socket) as Box<dyn Stream>,addr))
            }));
            }
            }
        }
    }
}
