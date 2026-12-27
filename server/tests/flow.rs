use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::{connect_async, tungstenite::Message, MaybeTlsStream, WebSocketStream};

struct C {
    ws: WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
    events: Vec<Value>,
    n: i64,
    id: i64,
    conn: i64,
}

impl C {
    async fn new(addr: &str, name: &str) -> C {
        let ws = connect_async(format!("ws://{addr}/ws")).await.unwrap().0;
        let mut c = C { ws, events: vec![], n: 0, id: 0, conn: 0 };
        let r = c.ok(json!({"op":"enter","name":name})).await;
        c.id = r["state"]["me"]["id"].as_i64().unwrap();
        c.conn = r["conn"].as_i64().unwrap();
        c
    }
    async fn call(&mut self, mut v: Value) -> Value {
        self.n += 1;
        v["id"] = json!(self.n);
        if (v["op"] == "enter" || v["op"] == "resume") && v["card"].is_null() {
            v["card"] = json!("a1".repeat(64));
        }
        self.ws.send(Message::text(v.to_string())).await.unwrap();
        loop {
            if let Message::Text(t) = self.ws.next().await.unwrap().unwrap() {
                let r: Value = serde_json::from_str(&t).unwrap();
                if r["re"] == self.n {
                    return r;
                }
                self.events.push(r);
            }
        }
    }
    async fn ok(&mut self, v: Value) -> Value {
        let r = self.call(v.clone()).await;
        assert!(r.get("error").is_none(), "{v} -> {r}");
        r["data"].clone()
    }
    async fn fails(&mut self, v: Value) {
        let r = self.call(v.clone()).await;
        assert!(r.get("error").is_some(), "deveria falhar: {v} -> {r}");
    }
    /// Eventos já entregues (um pedido serve de barreira).
    async fn seen(&mut self, ev: &str) -> Vec<Value> {
        self.call(json!({"op":"nada"})).await;
        let (hit, rest) = std::mem::take(&mut self.events).into_iter().partition(|e| e["ev"] == ev);
        self.events = rest;
        hit
    }
}

type Ws = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

async fn lane(addr: &str, ticket: Value, lane: &str) -> Ws {
    let mut ws = connect_async(format!("ws://{addr}/media")).await.unwrap().0;
    ws.send(Message::text(json!({"ticket":ticket,"lane":lane}).to_string())).await.unwrap();
    ws
}

async fn next_bin(ws: &mut Ws) -> Vec<u8> {
    let wait = async {
        loop {
            if let Message::Binary(b) = ws.next().await.unwrap().unwrap() {
                return b.to_vec();
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(3), wait).await.expect("nada chegou")
}

async fn start(name: &str) -> String {
    let path = std::env::temp_dir().join(format!("prosa-{name}-{}.db", std::process::id()));
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
    }
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(async move { prosa_server::serve(l, path.to_str().unwrap()).await.unwrap() });
    addr
}

#[tokio::test(flavor = "multi_thread")]
async fn accounts() {
    let addr = start("contas").await;
    let ws = connect_async(format!("ws://{addr}/ws")).await.unwrap().0;
    let mut a = C { ws, events: vec![], n: 0, id: 0, conn: 0 };
    a.fails(json!({"op":"server_create","name":"x"})).await; // sem login
    a.fails(json!({"op":"enter","name":"<b>"})).await;
    a.fails(json!({"op":"enter","name":"Ana","card":"velho"})).await; // app sem cifra
    let token = a.ok(json!({"op":"enter","name":"Ana"})).await["token"].clone();

    let ws = connect_async(format!("ws://{addr}/ws")).await.unwrap().0;
    let mut b = C { ws, events: vec![], n: 0, id: 0, conn: 0 };
    b.fails(json!({"op":"enter","name":"ANA"})).await;
    b.fails(json!({"op":"resume","token":"nada"})).await;
    b.ok(json!({"op":"resume","token":token})).await;
    b.ok(json!({"op":"logout","token":token})).await;

    let ws = connect_async(format!("ws://{addr}/ws")).await.unwrap().0;
    let mut c = C { ws, events: vec![], n: 0, id: 0, conn: 0 };
    c.fails(json!({"op":"resume","token":token})).await;
    let again = c.ok(json!({"op":"enter","name":"ana"})).await; // saiu da conta: o nome ficou livre
    assert_eq!(again["state"]["me"]["name"], "Ana");
}

#[tokio::test(flavor = "multi_thread")]
async fn friends_dm_and_call() {
    let addr = start("amigos").await;
    let (mut a, mut b, mut c) = (C::new(&addr, "Ana").await, C::new(&addr, "Beto").await, C::new(&addr, "Caio").await);

    a.fails(json!({"op":"dm_open","user":b.id})).await;
    a.ok(json!({"op":"friend_add","name":"beto"})).await;
    a.fails(json!({"op":"friend_accept","user":b.id})).await; // quem pediu não aceita
    a.fails(json!({"op":"dm_open","user":b.id})).await;
    b.ok(json!({"op":"friend_accept","user":a.id})).await;
    let dm = a.ok(json!({"op":"dm_open","user":b.id})).await;

    a.ok(json!({"op":"send","channel":dm,"text":"oi"})).await;
    assert_eq!(b.seen("msg").await[0]["msg"]["text"], "oi");
    c.fails(json!({"op":"history","channel":dm})).await;
    c.fails(json!({"op":"send","channel":dm,"text":"x"})).await;
    c.fails(json!({"op":"voice_join","channel":dm})).await;

    let ta = a.ok(json!({"op":"voice_join","channel":dm})).await;
    assert_eq!(b.seen("ring").await.len(), 1);
    let tb = b.ok(json!({"op":"voice_join","channel":dm})).await;
    c.fails(json!({"op":"voice_key","env":"x"})).await; // fora da chamada
    a.ok(json!({"op":"voice_key","env":"selada"})).await;
    let k = b.seen("voice_key").await;
    assert_eq!((&k[0]["env"], &k[0]["from"], &k[0]["user"]), (&json!("selada"), &json!(a.conn), &json!(a.id)));
    assert!(c.seen("voice_key").await.is_empty() && a.seen("voice_key").await.is_empty());

    assert!(lane(&addr, json!("falso"), "voice").await.next().await.is_none_or(|m| m.is_err() || m.unwrap().is_close()));
    let (mut va, mut vb) = (lane(&addr, ta.clone(), "voice").await, lane(&addr, tb.clone(), "voice").await);
    let (mut sa, mut sb) = (lane(&addr, ta, "video").await, lane(&addr, tb, "video").await);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    va.send(Message::binary(vec![0, 1, 0, 0, 0, 0, 42])).await.unwrap();
    assert_eq!(next_bin(&mut vb).await, [&(a.conn as u32).to_le_bytes()[..], &[0, 1, 0, 0, 0, 0, 42]].concat());

    // Vídeo: só para quem pediu, e só a partir de um quadro-chave.
    sa.send(Message::binary(vec![2, 1, 0, 0, 0, 0, 1])).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    sb.send(Message::text(json!({"watch":a.conn,"kind":2,"on":true}).to_string())).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    for (key, n) in [(0, 2), (1, 3), (0, 4)] {
        sa.send(Message::binary(vec![2, key, 0, 0, 0, 0, n])).await.unwrap();
    }
    assert_eq!(next_bin(&mut sb).await.last(), Some(&3));
    assert_eq!(next_bin(&mut sb).await.last(), Some(&4));

    b.ok(json!({"op":"friend_remove","user":a.id})).await;
    assert_eq!(a.seen("voice_out").await.len(), 1);
    a.fails(json!({"op":"send","channel":dm,"text":"x"})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn servers_and_permissions() {
    let addr = start("servidores").await;
    let (mut a, mut b, mut c) = (C::new(&addr, "Ana").await, C::new(&addr, "Beto").await, C::new(&addr, "Caio").await);
    let s = a.ok(json!({"op":"server_create","name":"Turma"})).await;
    let state = a.seen("sync").await.pop().unwrap()["state"]["servers"][0].clone();
    let (invite, text, voice) = (state["invite"].clone(), state["channels"][0]["id"].clone(), state["channels"][1]["id"].clone());

    b.fails(json!({"op":"history","channel":text})).await;
    b.fails(json!({"op":"server_join","invite":""})).await;
    b.ok(json!({"op":"server_join","invite":invite})).await;
    b.ok(json!({"op":"send","channel":text,"text":"cheguei"})).await;
    a.fails(json!({"op":"send","channel":voice,"text":"x"})).await;
    a.fails(json!({"op":"voice_join","channel":text})).await;
    let msg = a.ok(json!({"op":"history","channel":text})).await[0]["id"].clone();
    c.fails(json!({"op":"msg_delete","msg":msg})).await;

    for op in ["server_delete", "channel_create", "member_kick"] {
        b.fails(json!({"op":op,"server":s,"user":a.id,"name":"n"})).await;
    }
    b.fails(json!({"op":"channel_delete","channel":text})).await;

    a.ok(json!({"op":"voice_join","channel":voice})).await;
    b.ok(json!({"op":"voice_join","channel":voice,"cam":true})).await;
    let peers = a.seen("voice").await.pop().unwrap()["peers"].clone();
    assert_eq!((peers.as_array().unwrap().len(), &peers[1]["cam"]), (2, &json!(true)));

    a.ok(json!({"op":"member_kick","server":s,"user":b.id})).await;
    assert_eq!(b.seen("voice_out").await.len(), 1);
    b.fails(json!({"op":"history","channel":text})).await;
    b.fails(json!({"op":"server_join","invite":invite})).await;
    a.ok(json!({"op":"msg_delete","msg":msg})).await;
    a.ok(json!({"op":"server_delete","server":s})).await;
    a.fails(json!({"op":"history","channel":text})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_dm() {
    let addr = start("excluir").await;
    let (mut a, mut b, mut c) = (C::new(&addr, "Ana").await, C::new(&addr, "Beto").await, C::new(&addr, "Caio").await);
    a.ok(json!({"op":"friend_add","name":"Beto"})).await;
    b.ok(json!({"op":"friend_accept","user":a.id})).await;
    let dm = a.ok(json!({"op":"dm_open","user":b.id})).await;
    let (history, delete) = (json!({"op":"history","channel":dm}), json!({"op":"dm_delete","channel":dm}));
    let shown = |evs: Vec<Value>| evs.last().unwrap()["state"]["dms"].as_array().unwrap().len();
    a.ok(json!({"op":"send","channel":dm,"text":"antiga"})).await;
    c.fails(delete.clone()).await;

    // Some só para a Ana.
    a.seen("sync").await;
    a.ok(delete.clone()).await;
    assert_eq!(shown(a.seen("sync").await), 0);
    assert_eq!(a.ok(history.clone()).await, json!([]));
    assert_eq!(b.ok(history.clone()).await.as_array().unwrap().len(), 1);

    // Mensagem nova traz a conversa de volta, sem o que foi excluído.
    b.ok(json!({"op":"send","channel":dm,"text":"nova"})).await;
    assert_eq!(shown(a.seen("sync").await), 1);
    let h = a.ok(history.clone()).await;
    assert_eq!((h.as_array().unwrap().len(), &h[0]["text"]), (1, &json!("nova")));

    // Em chamada, não dá; abrir de novo pela lista de amigos a devolve vazia.
    b.ok(json!({"op":"voice_join","channel":dm})).await;
    b.fails(delete.clone()).await;
    b.ok(json!({"op":"voice_leave"})).await;
    b.ok(delete.clone()).await;
    a.ok(delete.clone()).await;
    a.seen("sync").await;
    assert_eq!(a.ok(json!({"op":"dm_open","user":b.id})).await, dm);
    assert_eq!(shown(a.seen("sync").await), 1);
    assert_eq!(a.ok(history.clone()).await, json!([]));
}
