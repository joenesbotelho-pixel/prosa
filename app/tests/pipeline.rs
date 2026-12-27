//! Precisa da pasta `runtime/obs` com o `prosa-obs.exe` e de uma tela ligada:
//! cargo test -p prosa -- --ignored --nocapture
use prosa::{capture::*, net::*, p2p, sandbox::*};
use serde_json::{json, Value};
use std::sync::{mpsc::channel, Arc};
use std::time::{Duration, Instant};

#[test]
#[ignore]
fn sandbox_holds() {
    let secret = std::env::temp_dir().join("prosa-segredo.txt");
    std::fs::write(&secret, "x").unwrap();
    // Uma porta local aberta, para "sem rede" não passar só por não haver ninguém ouvindo.
    let _l = std::net::TcpListener::bind("127.0.0.1:7700");
    assert_eq!(Sandbox::probe(&secret.to_string_lossy()).unwrap(), "arquivo=false rede=false processo=false");
}

#[test]
fn links() {
    let id = p2p::public_id(&p2p::new_key()).unwrap();
    let l = p2p::Link { rede: id.clone(), amigo: Some("Ana".into()) };
    assert_eq!(p2p::Link::parse(&format!(" {l}\n")), Some(l));
    assert_eq!(p2p::Link::parse(&format!("prosa:?rede={id}")).unwrap().amigo, None);
    for bad in ["", "prosa:?rede=", "prosa:?rede=abc", "magnet:?xt=1"] {
        assert_eq!(p2p::Link::parse(bad), None);
    }
}

/// Tela real -> OBS -> rede P2P -> servidor -> rede P2P -> caixa de areia -> quadro pronto.
#[test]
#[ignore]
fn screen_over_p2p() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let db = std::env::temp_dir().join(format!("prosa-p2p-{}.db", std::process::id()));
    let (key, l) = (p2p::new_key(), rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap());
    let server = l.local_addr().unwrap();
    rt.spawn(async move { prosa_server::serve(l, db.to_str().unwrap()).await.unwrap() });
    let _host = rt.block_on(p2p::host(&key, server)).unwrap();
    let t = Instant::now();
    let (_ep, via) = rt.block_on(p2p::join(&p2p::public_id(&key).unwrap())).unwrap();
    println!("rede achada só pela chave em {:?}", t.elapsed());

    let connect = |addr: std::net::SocketAddr, name: &str| {
        let base = format!("ws://{addr}");
        let (tx, rx) = channel();
        let net = Net::start(rt.handle(), base.clone(), move |e| drop(tx.send(e)));
        let name = name.to_string();
        let call = move |v: Value| -> Value {
            net.send(&v);
            loop {
                if let NetEvent::Msg(m) = rx.recv_timeout(Duration::from_secs(10)).unwrap() {
                    if m["re"] == v["id"] && !v["id"].is_null() {
                        assert!(m.get("error").is_none(), "{m}");
                        return m["data"].clone();
                    }
                }
            }
        };
        std::thread::sleep(Duration::from_millis(800));
        let auth = call(json!({"id":1,"op":"enter","name":name}));
        (base, call, auth["conn"].as_u64().unwrap() as u32)
    };
    let (ba, a, conn_a) = connect(server, "Ana");
    let (bb, b, _) = connect(via, "Beto");
    let s = a(json!({"id":2,"op":"server_create","name":"Teste"}));
    assert!(s.is_i64());
    let st = a(json!({"id":3,"op":"friend_add","name":"Beto"}));
    assert!(st.is_null());
    b(json!({"id":2,"op":"friend_add","name":"Ana"}));
    let dm = a(json!({"id":4,"op":"dm_open","user":2}));
    let ta = a(json!({"id":5,"op":"voice_join","channel":dm}));
    let tb = b(json!({"id":3,"op":"voice_join","channel":dm}));

    let (tx, rx) = channel();
    let sb = Arc::new(Sandbox::start(move |from, kind, d| drop(tx.send((from, kind, d, Instant::now())))).unwrap());
    let la = MediaLink::start(rt.handle(), &ba, ta.as_str().unwrap(), |_, _, _, _| {}, || {});
    let sb2 = sb.clone();
    let lb = MediaLink::start(rt.handle(), &bb, tb.as_str().unwrap(), move |f, k, key, d| sb2.push(f, k, key, d), || {});
    std::thread::sleep(Duration::from_millis(800));
    lb.watch(conn_a, 2, true);

    let src = list_sources().unwrap();
    let cfg = json!({"kind":"monitor","id":src["monitor"][0]["id"],"w":1920,"h":1080,"fps":60,"bitrate":8000,"audio":true});
    let video = la.video.clone();
    let _cap = Capture::start(&cfg, move |p| match p {
        Packet::Video { key, ms, data } => drop(video.try_send(frame(2, key, ms, &data))),
        Packet::Audio { ms, data } => drop(video.try_send(frame(3, true, ms, &data))),
        Packet::Info(i) => println!("captura: {i}"),
        Packet::End => {}
    })
    .unwrap();

    let (mut frames, mut samples, mut size, mut first, mut last) = (0, 0, (0, 0), None, None);
    let mut light = 0f32;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(9) {
        if let Ok((from, kind, d, at)) = rx.recv_timeout(Duration::from_millis(500)) {
            assert_eq!(from, conn_a);
            match d {
                Decoded::Video { w, h, nv12 } => {
                    assert_eq!((kind, nv12.len()), (2, (w * h) as usize * 3 / 2));
                    (frames, size) = (frames + 1, (w, h));
                    // Preto puro é 16: um quadro do tamanho certo ainda pode vir vazio.
                    let (sum, n) = nv12[..(w * h) as usize].iter().step_by(97).fold((0u64, 0u64), |(s, n), p| (s + *p as u64, n + 1));
                    light = light.max(sum as f32 / n as f32);
                    first.get_or_insert(at);
                    last = Some(at);
                }
                Decoded::Audio(p) => samples += p.len(),
            }
        }
    }
    let secs = last.unwrap().duration_since(first.unwrap()).as_secs_f32();
    println!("{size:?}: {frames} quadros em {secs:.1}s = {:.0} fps, {:.1}s de som", frames as f32 / secs, samples as f32 / 48000.0);
    println!("brilho {light:.0}");
    assert!(light > 20.0, "a imagem saiu preta");
    assert!(frames > 100 && samples > 48000);
}
