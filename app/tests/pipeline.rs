//! Precisa da pasta `runtime/obs` com o `prosa-obs.exe` e de uma tela ligada:
//! cargo test -p prosa -- --ignored --nocapture
use prosa::{capture::*, net::*, p2p, safe::Safe, sandbox::*};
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
    let l = p2p::Link { rede: id.clone(), amigo: Some("Ana".into()), chave: Some("0f".repeat(16)) };
    assert_eq!(p2p::Link::parse(&format!(" {l}\n")), Some(l));
    assert_eq!(p2p::Link::parse(&format!("prosa:?rede={id}")).unwrap().amigo, None);
    for bad in ["", "prosa:?rede=", "prosa:?rede=abc", "magnet:?xt=1"] {
        assert_eq!(p2p::Link::parse(bad), None);
    }
}

fn new_safe(name: &str) -> Safe {
    let p = std::env::temp_dir().join(format!("prosa-cofre-{name}-{:?}-{}.json", std::thread::current().id(), std::process::id()));
    let _ = std::fs::remove_file(&p);
    let s = Safe::open(p).unwrap();
    s.enter("teste", None);
    s
}

/// Dois apps e o servidor de verdade: o texto e a voz passam, e quem hospeda só vê o que está cifrado.
#[test]
fn host_sees_nothing() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let db = std::env::temp_dir().join(format!("prosa-cego-{}.db", std::process::id()));
    let (file, l) = (db.clone(), rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap());
    let base = format!("ws://{}", l.local_addr().unwrap());
    rt.spawn(async move { prosa_server::serve(l, db.to_str().unwrap()).await.unwrap() });
    let open = |name: &str| {
        let (safe, (tx, rx)) = (new_safe(name), channel());
        let net = Net::start(rt.handle(), base.clone(), safe.clone(), move |e| drop(tx.send(e)));
        let wait = move |ok: &dyn Fn(&Value) -> bool| loop {
            match rx.recv_timeout(Duration::from_secs(10)).expect("resposta") {
                NetEvent::Up => return Value::Null,
                NetEvent::Msg(m) if ok(&m) => return m,
                _ => {}
            }
        };
        wait(&|_| false);
        net.send(&json!({"id":1,"op":"enter","name":name}));
        let conn = wait(&|m| m["re"] == 1)["data"]["conn"].as_u64().unwrap() as u32;
        (net, wait, safe, conn)
    };
    let (a, wa, sa, conn_a) = open("Ana");
    let (b, wb, sb, _) = open("Beto");
    a.send(&json!({"id":2,"op":"friend_add","name":"Beto"}));
    wa(&|m| m["re"] == 2);
    b.send(&json!({"id":2,"op":"friend_accept","user":1}));
    wb(&|m| m["re"] == 2);
    a.send(&json!({"id":3,"op":"dm_open","user":2}));
    let dm = wa(&|m| m["re"] == 3)["data"].clone();
    a.send(&json!({"id":4,"op":"send","channel":dm,"text":"palavra-secreta"}));
    let m = wb(&|m| m["ev"] == "msg");
    assert_eq!((&m["msg"]["text"], &m["msg"]["seal"]), (&json!("palavra-secreta"), &json!("ok")));
    b.send(&json!({"id":3,"op":"history","channel":dm}));
    assert_eq!(wb(&|m| m["re"] == 3)["data"][0]["text"], "palavra-secreta");
    for ext in ["", "-wal"] {
        let raw = std::fs::read(format!("{}{ext}", file.display())).unwrap_or_default();
        assert!(!raw.windows(15).any(|w| w == b"palavra-secreta"), "texto aberto no banco");
    }

    a.send(&json!({"id":5,"op":"voice_join","channel":dm}));
    let ta = wa(&|m| m["re"] == 5)["data"].clone();
    b.send(&json!({"id":4,"op":"voice_join","channel":dm}));
    let tb = wb(&|m| m["re"] == 4)["data"].clone();
    let (tx, rx) = channel();
    let la = MediaLink::start(rt.handle(), &base, ta.as_str().unwrap(), sa.media(), |_, _, _, _| {}, || {});
    let _lb = MediaLink::start(rt.handle(), &base, tb.as_str().unwrap(), sb.media(), move |f, k, _, d| drop(tx.send((f, k, d))), || {});
    let mut got = vec![];
    // Dois segundos: passa pela troca de chave que a entrada do Beto causou.
    for i in 0..100u8 {
        la.voice.try_send(frame(0, true, i as u32 * 20, &[i; 40])).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        got.extend(rx.try_iter());
    }
    assert!(got.iter().all(|(f, k, d)| (*f, *k, d.len()) == (conn_a, 0, 40)));
    let first = got.first().unwrap().2[0];
    assert!(got.len() >= 97 - first as usize && first < 60, "chegaram {} a partir do {first}", got.len());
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
        let safe = new_safe(name);
        let net = Net::start(rt.handle(), base.clone(), safe.clone(), move |e| drop(tx.send(e)));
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
        (base, call, auth["conn"].as_u64().unwrap() as u32, safe)
    };
    let (ba, a, conn_a, sa) = connect(server, "Ana");
    let (bb, b, _, sb_) = connect(via, "Beto");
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
    let la = MediaLink::start(rt.handle(), &ba, ta.as_str().unwrap(), sa.media(), |_, _, _, _| {}, || {});
    let sb2 = sb.clone();
    let lb = MediaLink::start(rt.handle(), &bb, tb.as_str().unwrap(), sb_.media(), move |f, k, key, d| sb2.push(f, k, key, d), || {});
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
