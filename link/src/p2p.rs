//! Rede entre pessoas, sem servidor central. Cada rede é uma chave pública; o link
//! (no estilo dos magnet links) leva essa chave, e o endereço é achado na DHT do
//! BitTorrent. A conexão é QUIC cifrada, direta sempre que os roteadores deixam.
use futures_util::future::{select, BoxFuture, Either};
use iroh::dns::{BoxIter, DnsError, DnsResolver, FallbackMode, Resolver, TxtRecordData};
use iroh::endpoint::{presets, Connection};
use iroh::{Endpoint, EndpointId, SecretKey};
use iroh_mainline_address_lookup::DhtAddressLookup;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

const ALPN: &[u8] = b"prosa/1";

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub rede: String,
    pub amigo: Option<String>,
    /// Marca do cartão do amigo (`safe::mark`), para a rede não poder trocá-lo.
    pub chave: Option<String>,
}

impl Link {
    pub fn parse(s: &str) -> Option<Link> {
        let query = s.trim().strip_prefix("prosa:?")?;
        let get = |k: &str| query.split('&').find_map(|p| p.strip_prefix(k)).filter(|v| !v.is_empty()).map(str::to_string);
        let rede = get("rede=")?;
        rede.parse::<EndpointId>().ok()?;
        let chave = get("chave=").filter(|c| c.len() == 32 && c.bytes().all(|b| b.is_ascii_hexdigit()));
        Some(Link { rede, amigo: get("amigo="), chave })
    }
}

impl std::fmt::Display for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "prosa:?rede={}", self.rede)?;
        self.amigo.iter().try_for_each(|a| write!(f, "&amigo={a}"))?;
        self.chave.iter().try_for_each(|c| write!(f, "&chave={c}"))
    }
}

pub fn new_key() -> String {
    SecretKey::generate().to_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

fn key_from(hex: &str) -> Option<SecretKey> {
    let b: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
    Some(SecretKey::from_bytes(&<[u8; 32]>::try_from(b).ok()?))
}

pub fn public_id(hex: &str) -> Option<String> {
    key_from(hex).map(|k| k.public().to_string())
}

/// Pergunta ao sistema e aos DNS públicos ao mesmo tempo e fica com quem responder antes.
/// O iroh consulta só três servidores por vez, na ordem do sistema: se os primeiros do
/// provedor estão mudos, o prazo acaba antes dos outros, e a rede não é publicada nem achada.
#[derive(Debug)]
struct Dns {
    system: DnsResolver,
    public: DnsResolver,
}

const DNS_WAIT: Duration = Duration::from_secs(5);

impl Dns {
    fn new() -> Dns {
        Dns {
            system: DnsResolver::builder().with_system_defaults().with_fallback_mode(FallbackMode::Never).build(),
            public: DnsResolver::builder().with_fallback_mode(FallbackMode::Eager).build(),
        }
    }
}

/// A primeira resposta boa; se nenhuma vier, o erro de `a`.
async fn first<T>(a: impl Future<Output = Result<T, DnsError>>, b: impl Future<Output = Option<T>>) -> Result<T, DnsError> {
    match select(std::pin::pin!(a), std::pin::pin!(b)).await {
        Either::Left((Ok(v), _)) | Either::Right((Some(v), _)) => Ok(v),
        Either::Left((Err(e), b)) => b.await.ok_or(e),
        Either::Right((None, a)) => a.await,
    }
}

fn v4(ip: IpAddr) -> Option<Ipv4Addr> {
    if let IpAddr::V4(ip) = ip { Some(ip) } else { None }
}

fn v6(ip: IpAddr) -> Option<Ipv6Addr> {
    if let IpAddr::V6(ip) = ip { Some(ip) } else { None }
}

fn boxed<T: Send + 'static>(all: impl Iterator<Item = T>) -> BoxIter<T> {
    Box::new(all.collect::<Vec<_>>().into_iter())
}

/// Endereços pelo próprio sistema, que sabe pular um DNS mudo.
async fn by_system<T: Send + 'static>(host: String, pick: fn(IpAddr) -> Option<T>) -> Option<BoxIter<T>> {
    let mut all = tokio::net::lookup_host((host.trim_end_matches('.'), 0)).await.ok()?.filter_map(|a| pick(a.ip())).peekable();
    all.peek()?;
    Some(boxed(all))
}

impl Resolver for Dns {
    fn lookup_ipv4(&self, host: String) -> BoxFuture<'static, Result<BoxIter<Ipv4Addr>, DnsError>> {
        let dns = self.public.clone();
        Box::pin(async move {
            let system = by_system(host.clone(), v4);
            first(async { Ok(boxed(dns.lookup_ipv4(host, DNS_WAIT).await?.filter_map(v4))) }, system).await
        })
    }

    fn lookup_ipv6(&self, host: String) -> BoxFuture<'static, Result<BoxIter<Ipv6Addr>, DnsError>> {
        let dns = self.public.clone();
        Box::pin(async move {
            let system = by_system(host.clone(), v6);
            first(async { Ok(boxed(dns.lookup_ipv6(host, DNS_WAIT).await?.filter_map(v6))) }, system).await
        })
    }

    fn lookup_txt(&self, host: String) -> BoxFuture<'static, Result<BoxIter<TxtRecordData>, DnsError>> {
        let (public, system) = (self.public.clone(), self.system.clone());
        Box::pin(async move {
            async fn ask(dns: DnsResolver, host: String) -> Result<BoxIter<TxtRecordData>, DnsError> {
                Ok(boxed(dns.lookup_txt(host, DNS_WAIT).await?))
            }
            first(ask(public, host.clone()), async { ask(system, host).await.ok() }).await
        })
    }

    fn clear_cache(&self) {
        self.system.clear_cache();
        self.public.clear_cache();
    }

    fn reset(&self) -> Box<dyn Resolver> {
        Box::new(Dns::new())
    }
}

async fn endpoint(key: Option<SecretKey>) -> Result<Endpoint, String> {
    let mut b = Endpoint::builder(presets::N0).alpns(vec![ALPN.to_vec()]).address_lookup(DhtAddressLookup::builder()).dns_resolver(DnsResolver::custom(Dns::new()));
    if let Some(k) = key {
        b = b.secret_key(k);
    }
    b.bind().await.map_err(|e| format!("Não consegui abrir a rede: {e}"))
}

async fn pipe(tcp: TcpStream, conn: Connection, accepted: Option<(iroh::endpoint::SendStream, iroh::endpoint::RecvStream)>) {
    let _ = tcp.set_nodelay(true);
    let (send, recv) = match accepted {
        Some(s) => s,
        None => match conn.open_bi().await {
            Ok(s) => s,
            Err(_) => return,
        },
    };
    let mut quic = tokio::io::join(recv, send);
    let mut tcp = tcp;
    let _ = tokio::io::copy_bidirectional(&mut tcp, &mut quic).await;
}

/// Põe no ar a rede desta chave, ligada ao servidor local. Devolve quando estiver pronta.
pub async fn host(key_hex: &str, server: SocketAddr) -> Result<Endpoint, String> {
    let ep = endpoint(Some(key_from(key_hex).ok_or("Chave da rede inválida.")?)).await?;
    let accept = ep.clone();
    tokio::spawn(async move {
        while let Some(incoming) = accept.accept().await {
            tokio::spawn(async move {
                let Ok(conn) = incoming.await else { return };
                while let Ok(streams) = conn.accept_bi().await {
                    let conn = conn.clone();
                    tokio::spawn(async move {
                        if let Ok(tcp) = TcpStream::connect(server).await {
                            pipe(tcp, conn, Some(streams)).await;
                        }
                    });
                }
            });
        }
    });
    // Sem internet a rede local ainda serve; por isso não falha aqui.
    let _ = tokio::time::timeout(Duration::from_secs(10), ep.online()).await;
    Ok(ep)
}

/// Acha a rede pela chave e devolve um endereço local que leva até ela.
pub async fn join(rede: &str) -> Result<(Endpoint, SocketAddr), String> {
    let id: EndpointId = rede.parse().map_err(|_| "Esse link não é válido.")?;
    let ep = endpoint(None).await?;
    let net = &ep;
    let offline = |e: String| async move {
        eprintln!("rede: {e}");
        // Sem os servidores de apoio, o problema está deste lado, não no do amigo.
        match tokio::time::timeout(Duration::ZERO, net.online()).await {
            Ok(()) => "Ninguém atendeu nessa rede. Quem a criou precisa estar com o Prosa aberto.".to_string(),
            Err(_) => "Este aparelho não alcançou os servidores que ajudam a achar a rede. Confira sua internet e tente de novo.".to_string(),
        }
    };
    // Uma rede recém-aberta leva alguns segundos para aparecer, então insiste.
    let deadline = Instant::now() + Duration::from_secs(25);
    let first = loop {
        match tokio::time::timeout_at(deadline.into(), ep.connect(id, ALPN)).await {
            Ok(Ok(c)) => break c,
            Ok(Err(e)) if Instant::now() + Duration::from_secs(2) >= deadline => return Err(offline(e.to_string()).await),
            Ok(Err(_)) => tokio::time::sleep(Duration::from_secs(2)).await,
            Err(e) => return Err(offline(e.to_string()).await),
        }
    };
    let local = TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
    let addr = local.local_addr().map_err(|e| e.to_string())?;
    let (current, dial) = (Arc::new(Mutex::new(first)), ep.clone());
    tokio::spawn(async move {
        while let Ok((tcp, _)) = local.accept().await {
            let (current, dial) = (current.clone(), dial.clone());
            tokio::spawn(async move {
                let conn = {
                    let mut c = current.lock().await;
                    if c.close_reason().is_some() {
                        match dial.connect(id, ALPN).await {
                            Ok(new) => *c = new,
                            Err(_) => return,
                        }
                    }
                    c.clone()
                };
                pipe(tcp, conn, None).await;
            });
        }
    });
    Ok((ep, addr))
}
