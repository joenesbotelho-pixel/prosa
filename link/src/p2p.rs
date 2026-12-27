//! Rede entre pessoas, sem servidor central. Cada rede é uma chave pública; o link
//! (no estilo dos magnet links) leva essa chave, e o endereço é achado na DHT do
//! BitTorrent. A conexão é QUIC cifrada, direta sempre que os roteadores deixam.
use iroh::endpoint::{presets, Connection};
use iroh::{Endpoint, EndpointId, SecretKey};
use iroh_mainline_address_lookup::DhtAddressLookup;
use std::net::SocketAddr;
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

async fn endpoint(key: Option<SecretKey>) -> Result<Endpoint, String> {
    let mut b = Endpoint::builder(presets::N0).alpns(vec![ALPN.to_vec()]).address_lookup(DhtAddressLookup::builder());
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
    let offline = |e: &dyn std::fmt::Display| {
        eprintln!("rede: {e}");
        "Ninguém atendeu nessa rede. Quem a criou precisa estar com o Prosa aberto.".to_string()
    };
    // Uma rede recém-aberta leva alguns segundos para aparecer, então insiste.
    let deadline = Instant::now() + Duration::from_secs(25);
    let first = loop {
        match tokio::time::timeout_at(deadline.into(), ep.connect(id, ALPN)).await {
            Ok(Ok(c)) => break c,
            Ok(Err(e)) if Instant::now() + Duration::from_secs(2) >= deadline => return Err(offline(&e)),
            Ok(Err(_)) => tokio::time::sleep(Duration::from_secs(2)).await,
            Err(e) => return Err(offline(&e)),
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
