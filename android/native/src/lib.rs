//! Ponte entre o app Android (Kotlin, `Native.kt`) e a rede e a voz do Prosa.
//!
//! O Kotlin chama funções que não esperam e recebe tudo por duas filas: `event`
//! (JSON) e `video` (pacotes H.264). Cada fila é lida por uma thread própria dele.
use jni::objects::{JClass, JFloatArray, JIntArray, JObject, JString, ReleaseMode};
use jni::sys::{jboolean, jbyteArray, jfloat, jint, jlong, jstring};
use jni::JNIEnv;
use opusic_c::{Channels, Decoder, SampleRate};
use prosa_link::net::{MediaLink, Net, NetEvent};
use prosa_link::p2p;
use prosa_link::safe::Safe;
use prosa_link::voice::{encode_loop, Shared};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;

const VOICE: u8 = 0;
const SCREEN_AUDIO: u8 = 3;

#[derive(Default)]
struct Live {
    epoch: i64,
    search: Option<JoinHandle<()>>,
    tunnel: Option<iroh::Endpoint>,
    net: Option<Net>,
    base: String,
    media: Option<MediaLink>,
    mic: Option<SyncSender<Vec<f32>>>,
}

struct Core {
    rt: Runtime,
    shared: Arc<Shared>,
    live: Mutex<Live>,
    safe: OnceLock<Result<Safe, String>>,
    events: (Sender<String>, Mutex<Receiver<String>>),
    video: (SyncSender<Vec<u8>>, Mutex<Receiver<Vec<u8>>>),
}

static CORE: LazyLock<Core> = LazyLock::new(|| {
    let ((etx, erx), (vtx, vrx)) = (channel(), sync_channel(120));
    let shared = Arc::new(Shared::default());
    shared.in_gain.set(1.0);
    shared.out_gain.set(1.0);
    Core { rt: Runtime::new().expect("runtime"), shared, live: Default::default(), safe: OnceLock::new(), events: (etx, Mutex::new(erx)), video: (vtx, Mutex::new(vrx)) }
});

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Cada aviso leva a época em que nasceu, para o Kotlin descartar os de uma rede já deixada.
fn tell(epoch: i64, kind: &str, v: Value) {
    let _ = CORE.events.0.send(json!({ "epoch": epoch, "kind": kind, "v": v }).to_string());
}

fn text(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

fn give(env: &JNIEnv, s: String) -> jstring {
    env.new_string(s).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

fn safe() -> Result<Safe, String> {
    CORE.safe.get().cloned().unwrap_or(Err("Cofre fechado.".into()))
}

/// Uma vez por processo, antes de tudo: o iroh lê o DNS do aparelho por aqui, e as
/// chaves da pessoa ficam em `dir`, a pasta privada do app.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_start(mut env: JNIEnv, _: JClass, context: JObject, dir: JString) {
    let dir = text(&mut env, &dir);
    CORE.safe.get_or_init(|| Safe::open(std::path::Path::new(&dir).join("chaves.json")));
    #[cfg(target_os = "android")]
    if let (Ok(vm), Ok(ctx)) = (env.get_java_vm(), env.new_global_ref(context)) {
        // SAFETY: a VM e a referência global (esquecida de propósito) valem até o processo acabar.
        unsafe { iroh::dns::install_android_jni_context(vm.get_java_vm_pointer().cast(), ctx.as_obj().as_raw().cast()) };
        std::mem::forget(ctx);
    }
    #[cfg(not(target_os = "android"))]
    let _ = (env, context);
}

/// Lê um link: `{"rede", "amigo", "chave"}`, ou nulo se não for válido.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_parse(mut env: JNIEnv, _: JClass, link: JString) -> jstring {
    match p2p::Link::parse(&text(&mut env, &link)) {
        Some(l) => give(&env, json!({ "rede": l.rede, "amigo": l.amigo, "chave": l.chave }).to_string()),
        None => std::ptr::null_mut(),
    }
}

/// Marca da minha chave nesta rede, para o link de amigo.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_mark(env: JNIEnv, _: JClass) -> jstring {
    safe().map_or(std::ptr::null_mut(), |s| give(&env, s.my_mark()))
}

/// Código de segurança para comparar com `user`, ou nulo se a pessoa não tem chave.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_code(env: JNIEnv, _: JClass, user: jlong) -> jstring {
    safe().ok().and_then(|s| s.code(user)).map_or(std::ptr::null_mut(), |c| give(&env, c))
}

/// Procura a rede e mantém a ligação. `friend` e `mark` vêm do link e podem ser vazios. Avisa por "up", "down", "msg" ou "dead".
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_join(mut env: JNIEnv, _: JClass, epoch: jlong, rede: JString, friend: JString, mark: JString) {
    let [rede, friend, mark] = [&rede, &friend, &mark].map(|s| text(&mut env, s));
    leave();
    let safe = match safe() {
        Ok(s) => s,
        Err(e) => return tell(epoch, "dead", json!(e)),
    };
    safe.enter(&rede, (!mark.is_empty()).then_some((&friend, &mark)));
    let mut live = lock(&CORE.live);
    live.epoch = epoch;
    live.search = Some(CORE.rt.spawn(async move {
        match p2p::join(&rede).await {
            Ok((ep, addr)) => {
                let base = format!("ws://{addr}");
                let mut live = lock(&CORE.live);
                if live.epoch != epoch {
                    return; // desistiram enquanto procurava
                }
                live.net = Some(Net::start(CORE.rt.handle(), base.clone(), safe, move |e| match e {
                    NetEvent::Up => tell(epoch, "up", Value::Null),
                    NetEvent::Down(why) => tell(epoch, "down", json!(why)),
                    NetEvent::Msg(v) => tell(epoch, "msg", v),
                }));
                (live.tunnel, live.base) = (Some(ep), base);
            }
            Err(e) => tell(epoch, "dead", json!(e)),
        }
    }));
}

fn leave() {
    end_call();
    let old = std::mem::take(&mut *lock(&CORE.live));
    if let Some(s) = old.search {
        s.abort();
    }
    CORE.rt.spawn(async move {
        // Dá tempo de um último pedido (sair da conta) ser enviado.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        drop(old.net);
        if let Some(ep) = old.tunnel {
            ep.close().await;
        }
    });
}

#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_leave(_: JNIEnv, _: JClass) {
    leave();
}

/// O aparelho trocou de rede (Wi-Fi, dados); o iroh não percebe sozinho no Android.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_networkChanged(_: JNIEnv, _: JClass) {
    if let Some(ep) = lock(&CORE.live).tunnel.clone() {
        CORE.rt.spawn(async move { ep.network_change().await });
    }
}

#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_send(mut env: JNIEnv, _: JClass, v: JString) {
    let v = text(&mut env, &v);
    if let (Some(n), Ok(v)) = (&lock(&CORE.live).net, serde_json::from_str::<Value>(&v)) {
        n.send(&v);
    }
}

/// Espera o próximo aviso.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_event(env: JNIEnv, _: JClass) -> jstring {
    let e = lock(&CORE.events.1).recv();
    e.map_or(std::ptr::null_mut(), |s| give(&env, s))
}

/// Espera o próximo quadro: u32 origem, u8 tipo, u8 é-quadro-chave, H.264.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_video(env: JNIEnv, _: JClass) -> jbyteArray {
    let p = lock(&CORE.video.1).recv();
    p.ok().and_then(|p| env.byte_array_from_slice(&p).ok()).map_or(std::ptr::null_mut(), |a| a.into_raw())
}

// ---- chamada ----

/// Abre voz e vídeo com o bilhete de `voice_join`. Avisa por "media_down" se cair.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_call(mut env: JNIEnv, _: JClass, epoch: jlong, ticket: JString) {
    let ticket = text(&mut env, &ticket);
    let decoders = Arc::new(Mutex::new(HashMap::<(u32, u8), Decoder>::new()));
    let skipping = Arc::new(Mutex::new(HashSet::<(u32, u8)>::new()));
    let on = move |from: u32, kind: u8, key: bool, data: Vec<u8>| {
        if matches!(kind, VOICE | SCREEN_AUDIO) {
            let mut all = lock(&decoders);
            if let std::collections::hash_map::Entry::Vacant(e) = all.entry((from, kind)) {
                let Ok(d) = Decoder::new(Channels::Stereo, SampleRate::Hz48000) else { return };
                e.insert(d);
            }
            let mut pcm = [0f32; 5760 * 2]; // 120 ms, o máximo do Opus
            if let Some(Ok(n)) = all.get_mut(&(from, kind)).map(|d| d.decode_float_to_slice(&data, &mut pcm, false)) {
                let pcm: Vec<[f32; 2]> = pcm[..n * 2].chunks_exact(2).map(|s| [s[0], s[1]]).collect();
                CORE.shared.play((from, kind), &pcm);
            }
            return;
        }
        // Se o celular não acompanha, pula até o próximo quadro-chave.
        let mut skip = lock(&skipping);
        if skip.contains(&(from, kind)) && !key {
            return;
        }
        let mut p = from.to_le_bytes().to_vec();
        p.extend([kind, key as u8]);
        p.extend(data);
        if CORE.video.0.try_send(p).is_ok() {
            skip.remove(&(from, kind));
        } else {
            skip.insert((from, kind));
        }
    };
    let Ok(safe) = safe() else { return };
    let mut live = lock(&CORE.live);
    let link = MediaLink::start(CORE.rt.handle(), &live.base, &ticket, safe.media(), on, move || tell(epoch, "media_down", Value::Null));
    *lock(&CORE.shared.sink) = Some(link.voice.clone());
    live.media = Some(link);
}

fn end_call() {
    *lock(&CORE.shared.sink) = None;
    lock(&CORE.live).media = None;
    CORE.shared.forget(|_, _| false);
}

#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_hangup(_: JNIEnv, _: JClass) {
    end_call();
}

#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_watch(_: JNIEnv, _: JClass, conn: jint, kind: jint, on: jboolean) {
    if let Some(m) = &lock(&CORE.live).media {
        m.watch(conn as u32, kind as u8, on != 0);
    }
}

/// Quem está na sala agora; o som de quem saiu é descartado.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_people(env: JNIEnv, _: JClass, conns: JIntArray) {
    let mut v = vec![0; env.get_array_length(&conns).unwrap_or(0) as usize];
    if env.get_int_array_region(&conns, 0, &mut v).is_ok() {
        CORE.shared.forget(|c, _| v.contains(&(c as i32)));
    }
}

#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_flags(_: JNIEnv, _: JClass, muted: jboolean, deaf: jboolean, denoise: jboolean) {
    CORE.shared.muted.store(muted != 0, Relaxed);
    CORE.shared.deaf.store(deaf != 0, Relaxed);
    CORE.shared.denoise.store(denoise != 0, Relaxed);
}

/// Volume da voz de alguém, de 0 a 1; `conn` 0 é o próprio microfone.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_level(_: JNIEnv, _: JClass, conn: jint) -> jfloat {
    if conn == 0 {
        CORE.shared.mic.get()
    } else {
        CORE.shared.level((conn as u32, VOICE))
    }
}

/// Som do microfone, mono a 48 kHz. Vazio encerra a captura.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_mic(env: JNIEnv, _: JClass, pcm: JFloatArray, n: jint) {
    let mut live = lock(&CORE.live);
    if n <= 0 {
        live.mic = None;
        CORE.shared.mic.set(0.0);
        return;
    }
    let mut v = vec![0f32; n as usize];
    if env.get_float_array_region(&pcm, 0, &mut v).is_err() {
        return;
    }
    let tx = live.mic.get_or_insert_with(|| {
        let (tx, rx) = sync_channel(64);
        std::thread::spawn(move || encode_loop(CORE.shared.clone(), rx, 48_000));
        tx
    });
    let _ = tx.try_send(v);
}

/// Preenche `out` (estéreo intercalado a 48 kHz) com o que há para ouvir.
#[no_mangle]
pub extern "system" fn Java_app_prosa_Native_play(mut env: JNIEnv, _: JClass, out: JFloatArray) {
    let deaf = CORE.shared.deaf.load(Relaxed);
    // SAFETY: ninguém mais usa o vetor durante a chamada, e nada aqui volta à VM.
    let Ok(mut out) = (unsafe { env.get_array_elements(&out, ReleaseMode::CopyBack) }) else { return };
    let mut m = CORE.shared.mixer();
    for f in out.chunks_exact_mut(2) {
        let s = Shared::mix(&mut m);
        f.copy_from_slice(&if deaf { [0.0; 2] } else { s.map(|x| x.clamp(-1.0, 1.0)) });
    }
}
