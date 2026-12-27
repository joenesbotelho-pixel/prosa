//! Motor de captura do Prosa sobre a libobs, a biblioteca do OBS Studio.
//!
//! `prosa-obs list`          escreve em JSON o que dá para capturar.
//! `prosa-obs run <json>`    captura e codifica até a entrada padrão fechar.
//!
//! No modo `run`, a saída padrão leva pacotes: u32 tamanho, u8 tipo, u8 é-quadro-chave,
//! u32 tempo em ms e os dados. Tipos: 1 = H.264 (Annex B), 2 = Opus 48 kHz estéreo,
//! 3 = JSON com informações da transmissão. O registro do OBS vai para a saída de erro.
//!
//! Precisa ficar em `obs/bin/64bit`, ao lado da `obs.dll`.
use libobs::*;
use serde_json::{json, Value};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::{Read, Write};
use std::ptr::null_mut;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::OnceLock;
use std::time::Duration;

/// Da placa de vídeo para o processador; usa o primeiro que funcionar.
const ENCODERS: [(&str, &str); 4] = [
    ("obs_nvenc_h264_tex", "NVIDIA NVENC"),
    ("h264_texture_amf", "AMD AMF"),
    ("obs_qsv11_v2", "Intel QuickSync"),
    ("obs_x264", "x264 (processador)"),
];
const MODULES: [&str; 7] = ["win-capture", "win-wasapi", "win-dshow", "obs-ffmpeg", "obs-nvenc", "obs-qsv11", "obs-x264"];

type Packet = (u8, bool, u32, Vec<u8>);
static PACKETS: OnceLock<SyncSender<Packet>> = OnceLock::new();

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

unsafe fn text(p: *const c_char) -> String {
    if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
}

fn die(msg: &str) -> ! {
    eprintln!("prosa-obs: {msg}");
    send(3, false, 0, json!({ "error": msg }).to_string().into_bytes());
    std::thread::sleep(Duration::from_millis(200));
    std::process::exit(1)
}

fn send(kind: u8, key: bool, ms: u32, data: Vec<u8>) {
    if let Some(tx) = PACKETS.get() {
        let _ = tx.send((kind, key, ms, data));
    }
}

// ---- registro ----

extern "C" {
    fn __stdio_common_vsprintf(opt: u64, buf: *mut c_char, n: usize, fmt: *const c_char, loc: *mut c_void, args: va_list) -> c_int;
}

// Sem isto a libobs escreveria o registro na saída padrão, no meio dos pacotes.
unsafe extern "C" fn on_log(level: c_int, fmt: *const c_char, args: va_list, _: *mut c_void) {
    if level > 300 {
        return;
    }
    let mut buf = [0 as c_char; 2048];
    __stdio_common_vsprintf(2, buf.as_mut_ptr(), buf.len() - 1, fmt, null_mut(), args);
    eprintln!("obs: {}", text(buf.as_ptr()));
}

// ---- saída própria: recebe do OBS os pacotes já codificados ----

unsafe extern "C" fn out_name(_: *mut c_void) -> *const c_char {
    c"Prosa".as_ptr()
}
unsafe extern "C" fn out_create(_: *mut obs_data_t, out: *mut obs_output_t) -> *mut c_void {
    out as _
}
unsafe extern "C" fn out_destroy(_: *mut c_void) {}
unsafe extern "C" fn out_start(data: *mut c_void) -> bool {
    let out = data as *mut obs_output_t;
    obs_output_can_begin_data_capture(out, 0) && obs_output_initialize_encoders(out, 0) && obs_output_begin_data_capture(out, 0)
}
unsafe extern "C" fn out_stop(data: *mut c_void, _: u64) {
    obs_output_end_data_capture(data as _);
}
unsafe extern "C" fn out_packet(_: *mut c_void, p: *mut encoder_packet) {
    if p.is_null() {
        return;
    }
    let p = &*p;
    let body = std::slice::from_raw_parts(p.data, p.size);
    let ms = (p.pts.max(0) as i128 * 1000 * p.timebase_num as i128 / p.timebase_den.max(1) as i128) as u32;
    if p.type_ != obs_encoder_type_OBS_ENCODER_VIDEO {
        return send(2, true, ms, body.to_vec());
    }
    let mut data = Vec::new();
    if p.keyframe {
        // Repete SPS/PPS em cada quadro-chave: quem chega no meio consegue abrir.
        let (mut extra, mut n) = (null_mut(), 0);
        if obs_encoder_get_extra_data(p.encoder, &mut extra, &mut n) && !extra.is_null() {
            data.extend_from_slice(std::slice::from_raw_parts(extra, n));
        }
    }
    data.extend_from_slice(body);
    send(1, p.keyframe, ms, data);
}

// ---- inicialização ----

unsafe fn video(w: u32, h: u32, fps: u32) {
    let mut v: obs_video_info = std::mem::zeroed();
    v.graphics_module = c"libobs-d3d11".as_ptr();
    (v.fps_num, v.fps_den) = (fps, 1);
    (v.base_width, v.base_height, v.output_width, v.output_height) = (w, h, w, h);
    v.output_format = video_format_VIDEO_FORMAT_NV12;
    v.gpu_conversion = true;
    v.colorspace = video_colorspace_VIDEO_CS_709;
    v.range = video_range_type_VIDEO_RANGE_PARTIAL;
    v.scale_type = obs_scale_type_OBS_SCALE_BICUBIC;
    let r = obs_reset_video(&mut v);
    if r != OBS_VIDEO_SUCCESS as c_int {
        die(&format!("a placa de vídeo recusou {w}x{h} (código {r})"));
    }
    // Os mesmos níveis do OBS Studio. Sem isto o branco vale zero e a imagem sai preta.
    obs_set_video_levels(300.0, 1000.0);
}

unsafe fn startup(w: u32, h: u32, fps: u32) {
    // Sem DPI por monitor o Windows nega a duplicação de tela (DXGI) que o OBS usa.
    use windows::Win32::UI::HiDpi::*;
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    base_set_log_handler(Some(on_log), null_mut());
    // A libobs procura os próprios arquivos a partir de bin/64bit.
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        let _ = std::env::set_current_dir(dir);
    }
    if !obs_startup(c"pt-BR".as_ptr(), std::ptr::null(), null_mut()) {
        die("não consegui iniciar a libobs");
    }
    video(w, h, fps);
    let a = obs_audio_info { samples_per_sec: 48000, speakers: speaker_layout_SPEAKERS_STEREO };
    obs_reset_audio(&a);
    for m in MODULES {
        let (bin, data) = (c(&format!("../../obs-plugins/64bit/{m}.dll")), c(&format!("../../data/obs-plugins/{m}")));
        let mut module = null_mut();
        if obs_open_module(&mut module, bin.as_ptr(), data.as_ptr()) == MODULE_SUCCESS as c_int {
            obs_init_module(module);
        }
    }
    obs_post_load_modules();
}

unsafe fn options(source: &str, property: &str) -> Vec<Value> {
    let props = obs_get_source_properties(c(source).as_ptr());
    if props.is_null() {
        return vec![];
    }
    let p = obs_properties_get(props, c(property).as_ptr());
    let n = if p.is_null() { 0 } else { obs_property_list_item_count(p) };
    let list = (0..n)
        .filter(|i| !obs_property_list_item_disabled(p, *i))
        .map(|i| json!({ "id": text(obs_property_list_item_string(p, i)), "name": text(obs_property_list_item_name(p, i)) }))
        .filter(|v| !matches!(v["id"].as_str(), Some("" | "DUMMY")))
        .collect();
    obs_properties_destroy(props);
    list
}

unsafe fn encoders() -> Vec<(&'static str, &'static str)> {
    let mut have = vec![];
    let mut id = std::ptr::null();
    let mut i = 0;
    while obs_enum_encoder_types(i, &mut id) {
        have.push(text(id));
        i += 1;
    }
    ENCODERS.into_iter().filter(|(id, _)| have.iter().any(|h| h == id)).collect()
}

/// Converte um objeto JSON simples em configurações do OBS.
unsafe fn settings(v: Value) -> *mut obs_data_t {
    let d = obs_data_create_from_json(c(&v.to_string()).as_ptr());
    if d.is_null() { obs_data_create() } else { d }
}

unsafe fn source(id: &str, v: Value) -> *mut obs_source_t {
    let s = settings(v);
    let src = obs_source_create(c(id).as_ptr(), c(id).as_ptr(), s, null_mut());
    obs_data_release(s);
    src
}

/// Cabe em `max` mantendo a proporção, sem ampliar; H.264 exige lados pares.
fn fit(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let k = (max_w as f64 / w as f64).min(max_h as f64 / h as f64).min(1.0);
    let even = |x: f64| ((x.round() as u32) & !1).max(16);
    (even(w as f64 * k), even(h as f64 * k))
}

unsafe fn run(cfg: Value) {
    let num = |k: &str, d: u64| cfg[k].as_u64().unwrap_or(d) as u32;
    let (max_w, max_h) = (num("w", 1920).clamp(160, 3840), num("h", 1080).clamp(120, 2160));
    let (fps, bitrate) = (num("fps", 30).clamp(5, 120), num("bitrate", 6000).clamp(200, 50000));
    let (kind, id) = (cfg["kind"].as_str().unwrap_or(""), cfg["id"].as_str().unwrap_or(""));
    startup(max_w, max_h, fps);

    // Em monitor HDR, sem `force_sdr` o OBS comprime o brilho e a imagem sai apagada;
    // com ele, o próprio Windows entrega as cores que a pessoa vê.
    let src = match kind {
        "monitor" => source("monitor_capture", json!({ "monitor_id": id, "method": cfg["method"].as_u64().unwrap_or(0), "capture_cursor": true, "force_sdr": true })),
        "window" => source("window_capture", json!({ "window": id, "method": 2, "priority": 2, "cursor": true, "client_area": true, "force_sdr": true })),
        "game" => source("game_capture", json!({ "window": id, "capture_mode": "window", "priority": 2, "capture_cursor": true })),
        "camera" => source("dshow_input", json!({ "video_device_id": id, "active": true })),
        _ => die("tipo de captura desconhecido"),
    };
    if src.is_null() {
        die("o OBS não conseguiu abrir essa fonte");
    }
    // A câmera traz microfone junto em alguns modelos; a voz já vai por outro caminho.
    obs_source_set_audio_mixers(src, 0);

    // Fontes só capturam quando alguém as mostra, e o tamanho só aparece no primeiro quadro.
    obs_source_inc_showing(src);
    for _ in 0..50 {
        if obs_source_get_width(src) > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let (sw, sh) = (obs_source_get_width(src), obs_source_get_height(src));
    if sw == 0 || sh == 0 {
        die(match kind {
            "game" => "o jogo não entregou imagem; tente compartilhar como janela",
            "camera" => "a câmera não entregou imagem; veja se outro programa está usando",
            _ => "a fonte não entregou imagem; ela está minimizada?",
        });
    }
    let (w, h) = fit(sw, sh, max_w, max_h);
    video(w, h, fps);
    // A cena vem depois: a libobs guarda posições relativas ao quadro que existia ao criá-la.
    let scene = obs_scene_create(c"prosa".as_ptr());
    let item = obs_scene_add(scene, src);
    obs_set_output_source(0, obs_scene_get_source(scene));
    let mut size: vec2 = std::mem::zeroed();
    size.__bindgen_anon_1.ptr = [w as f32, h as f32];
    obs_sceneitem_set_bounds_type(item, obs_bounds_type_OBS_BOUNDS_SCALE_INNER);
    obs_sceneitem_set_bounds(item, &size);
    obs_sceneitem_set_scale_filter(item, obs_scale_type_OBS_SCALE_BICUBIC);

    let with_audio = cfg["audio"] == true;
    if with_audio {
        // De janela e jogo sai só o som daquele programa; de tela, o som do PC todo.
        let a = match kind {
            "monitor" => source("wasapi_output_capture", json!({ "device_id": "default" })),
            _ => source("wasapi_process_output_capture", json!({ "window": id, "priority": 2 })),
        };
        if !a.is_null() {
            obs_source_set_audio_mixers(a, 1);
            obs_set_output_source(1, a);
        }
    }

    let mut info: obs_output_info = std::mem::zeroed();
    info.id = c"prosa_output".as_ptr();
    info.flags = OBS_OUTPUT_ENCODED | if with_audio { OBS_OUTPUT_AV } else { OBS_OUTPUT_VIDEO };
    info.get_name = Some(out_name);
    info.create = Some(out_create);
    info.destroy = Some(out_destroy);
    info.start = Some(out_start);
    info.stop = Some(out_stop);
    info.encoded_packet = Some(out_packet);
    obs_register_output_s(&info, std::mem::size_of::<obs_output_info>());

    let want = cfg["encoder"].as_str().unwrap_or("");
    let mut list = encoders();
    list.sort_by_key(|(id, _)| *id != want); // ordenação estável: o pedido vai na frente
    let mut started = null_mut();
    for (id, name) in list {
        let mut s = json!({ "rate_control": "CBR", "bitrate": bitrate, "keyint_sec": 2, "bf": 0, "profile": "high" });
        match id {
            "obs_x264" => {
                s["preset"] = json!("veryfast");
                s["tune"] = json!("zerolatency");
            }
            "h264_texture_amf" => s["preset"] = json!("balanced"),
            "obs_nvenc_h264_tex" => s["tune"] = json!("ll"),
            _ => s["latency"] = json!("ultra-low"),
        }
        let s = settings(s);
        let v = obs_video_encoder_create(c(id).as_ptr(), c"video".as_ptr(), s, null_mut());
        obs_data_release(s);
        if v.is_null() {
            continue;
        }
        obs_encoder_set_video(v, obs_get_video());
        let out = obs_output_create(c"prosa_output".as_ptr(), c"saida".as_ptr(), null_mut(), null_mut());
        obs_output_set_video_encoder(out, v);
        if with_audio {
            let s = settings(json!({ "bitrate": 160 }));
            let a = obs_audio_encoder_create(c"ffmpeg_opus".as_ptr(), c"audio".as_ptr(), s, 0, null_mut());
            obs_data_release(s);
            obs_encoder_set_audio(a, obs_get_audio());
            obs_output_set_audio_encoder(out, a, 0);
        }
        if obs_output_start(out) {
            send(3, false, 0, json!({ "w": w, "h": h, "fps": fps, "encoder": name }).to_string().into_bytes());
            started = out;
            break;
        }
        eprintln!("prosa-obs: {id} falhou: {}", text(obs_output_get_last_error(out)));
        obs_output_release(out);
        obs_encoder_release(v);
    }
    if started.is_null() {
        die("nenhum codificador de vídeo funcionou");
    }

    // O app fecha a nossa entrada para encerrar (ou ela fecha sozinha se ele cair).
    let mut buf = [0u8; 64];
    while matches!(std::io::stdin().read(&mut buf), Ok(n) if n > 0) {}
    // Se o encerramento limpo travar, sai assim mesmo.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(3));
        std::process::exit(0)
    });
    obs_output_stop(started);
    obs_set_output_source(0, null_mut());
    obs_set_output_source(1, null_mut());
    obs_source_release(src); // solta o gancho do jogo
    std::thread::sleep(Duration::from_millis(300));
    std::process::exit(0);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // SAFETY: a libobs é usada só nesta thread; os callbacks acima apenas copiam dados.
    unsafe {
        match (args.get(1).map(String::as_str), args.get(2)) {
            (Some("list"), _) => {
                startup(640, 360, 30);
                let out = json!({
                    "monitor": options("monitor_capture", "monitor_id"),
                    "window": options("window_capture", "window"),
                    "game": options("game_capture", "window"),
                    "camera": options("dshow_input", "video_device_id"),
                    "encoders": encoders().iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
                });
                println!("{out}");
                let _ = std::io::stdout().flush();
                std::process::exit(0);
            }
            (Some("run"), Some(cfg)) => {
                let (tx, rx) = sync_channel::<Packet>(600);
                let _ = PACKETS.set(tx);
                std::thread::spawn(move || {
                    let mut out = std::io::stdout().lock();
                    for (kind, key, ms, data) in rx {
                        let mut head = (data.len() as u32).to_le_bytes().to_vec();
                        head.extend([kind, key as u8]);
                        head.extend(ms.to_le_bytes());
                        if out.write_all(&head).and_then(|_| out.write_all(&data)).and_then(|_| out.flush()).is_err() {
                            std::process::exit(0);
                        }
                    }
                });
                match serde_json::from_str(cfg) {
                    Ok(v) => run(v),
                    Err(_) => die("configuração inválida"),
                }
            }
            _ => eprintln!("uso: prosa-obs list | prosa-obs run <json>"),
        }
    }
}
