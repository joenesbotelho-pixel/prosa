//! Roda o `prosa-decoder` num AppContainer, a caixa de areia do Windows usada também
//! pelos navegadores: sem capacidades, ele não abre arquivos do usuário nem a rede.
//! Tudo o que volta de lá é tratado como não confiável.
use std::io::{BufReader, Read, Write};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::collections::HashSet;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::Mutex;
use windows::core::{w, Result as WinResult, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Isolation::*;
use windows::Win32::Security::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::*;

pub const NO_WINDOW: u32 = 0x0800_0000;

pub enum Decoded {
    Audio(Vec<[f32; 2]>),
    Video { w: u32, h: u32, nv12: Vec<u8> },
}

type Job = (u32, u8, bool, Vec<u8>);

pub struct Sandbox {
    tx: SyncSender<Job>,
    /// Vídeos que perderam um quadro e esperam o próximo quadro-chave.
    lost: Mutex<HashSet<(u32, u8)>>,
    // Fechar o job encerra o processo junto com o app, aconteça o que acontecer.
    _job: OwnedHandle,
}

struct Child {
    stdin: std::fs::File,
    stdout: std::fs::File,
    job: OwnedHandle,
}

fn exe() -> PathBuf {
    let mut p = std::env::current_exe().unwrap_or_default();
    p.set_file_name("prosa-decoder.exe");
    if !p.exists() {
        // Testes rodam em target/debug/deps ou mais fundo.
        if let Some(d) = p.ancestors().map(|a| a.join("prosa-decoder.exe")).find(|c| c.exists()) {
            return d;
        }
    }
    p
}

fn spawn(args: &str) -> WinResult<Child> {
    let exe = exe();
    // A caixa de areia só enxerga o que "todos os pacotes de aplicativo" podem ler.
    let _ = std::process::Command::new("icacls")
        .arg(&exe)
        .args(["/grant", "*S-1-15-2-1:(RX)"])
        .creation_flags(NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let app = wide(&exe.to_string_lossy());
    let mut cmd = wide(&format!("\"{}\" {args}", exe.display()));

    // SAFETY: todos os buffers passados ao Windows vivem até o fim da função, e cada
    // identificador criado vira um dono único ou é fechado aqui.
    unsafe {
        let name = w!("Prosa.Decoder");
        let sid = CreateAppContainerProfile(name, w!("Prosa"), w!("Decodificador isolado do Prosa"), None)
            .or_else(|_| DeriveAppContainerSidFromAppContainerName(name))?;
        let inherit = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, bInheritHandle: true.into(), ..Default::default() };
        let pipe = || -> WinResult<(HANDLE, HANDLE)> {
            let (mut r, mut w) = Default::default();
            CreatePipe(&mut r, &mut w, Some(&inherit), 4 << 20)?;
            Ok((r, w))
        };
        let ((child_in, stdin), (stdout, child_out)) = (pipe()?, pipe()?);
        SetHandleInformation(stdin, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0))?;
        SetHandleInformation(stdout, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0))?;

        let caps = SECURITY_CAPABILITIES { AppContainerSid: sid, ..Default::default() };
        let handles = [child_in, child_out];
        let mut size = 0;
        let _ = InitializeProcThreadAttributeList(None, 2, None, &mut size);
        let mut mem = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(mem.as_mut_ptr() as _);
        InitializeProcThreadAttributeList(Some(list), 2, None, &mut size)?;
        UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize, Some(&caps as *const _ as _), size_of_val(&caps), None, None)?;
        // Só estes dois identificadores são herdados; nada mais do app vaza para lá.
        UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, Some(handles.as_ptr() as _), size_of_val(&handles), None, None)?;

        let mut si = STARTUPINFOEXW { lpAttributeList: list, ..Default::default() };
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        (si.StartupInfo.hStdInput, si.StartupInfo.hStdOutput) = handles.into();
        let mut pi = PROCESS_INFORMATION::default();
        let flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_SUSPENDED;
        let r = CreateProcessW(PCWSTR(app.as_ptr()), Some(PWSTR(cmd.as_mut_ptr())), None, None, true, flags, None, w!("C:\\Windows\\System32"), &si.StartupInfo, &mut pi);
        DeleteProcThreadAttributeList(list);
        FreeSid(sid);
        let _ = CloseHandle(child_in);
        let _ = CloseHandle(child_out);
        let (stdin, stdout) = (std::fs::File::from_raw_handle(stdin.0), std::fs::File::from_raw_handle(stdout.0));
        r?;

        let job = CreateJobObjectW(None, None)?;
        let mut lim = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        lim.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        lim.BasicLimitInformation.ActiveProcessLimit = 1;
        lim.ProcessMemoryLimit = 2 << 30;
        let limited = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &lim as *const _ as _, size_of_val(&lim) as u32)
            .and_then(|_| AssignProcessToJobObject(job, pi.hProcess));
        let job = OwnedHandle::from_raw_handle(job.0);
        match &limited {
            Ok(()) => drop(ResumeThread(pi.hThread)),
            // Sem os limites não roda: melhor ficar sem vídeo do que sem isolamento.
            Err(_) => drop(TerminateProcess(pi.hProcess, 1)),
        }
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
        limited?;
        Ok(Child { stdin, stdout, job })
    }
}

fn parse(kind: u8, b: &[u8]) -> Option<Decoded> {
    if matches!(kind, 0 | 3) {
        let f = |c: &[u8]| f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        let clean = |x: f32| if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
        return Some(Decoded::Audio(b.chunks_exact(8).map(|c| [clean(f(c)), clean(f(&c[4..]))]).collect()));
    }
    let (w, h) = (u32::from_le_bytes(b.get(..4)?.try_into().ok()?), u32::from_le_bytes(b.get(4..8)?.try_into().ok()?));
    let ok = (2..=4096).contains(&w) && (2..=4096).contains(&h) && w % 2 == 0 && h % 2 == 0 && b.len() - 8 == (w * h) as usize * 3 / 2;
    ok.then(|| Decoded::Video { w, h, nv12: b[8..].to_vec() })
}

impl Sandbox {
    pub fn start(on: impl Fn(u32, u8, Decoded) + Send + 'static) -> Result<Self, String> {
        let Child { mut stdin, stdout, job } = spawn("run").map_err(|e| format!("Não consegui iniciar o decodificador isolado: {e}"))?;
        let (tx, rx) = sync_channel::<Job>(400);
        std::thread::spawn(move || {
            for (from, kind, key, data) in rx {
                let mut b = (data.len() as u32).to_le_bytes().to_vec();
                b.extend(from.to_le_bytes());
                b.extend([kind, key as u8]);
                b.extend(data);
                if stdin.write_all(&b).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let mut r = BufReader::with_capacity(1 << 20, stdout);
            let mut head = [0u8; 9];
            while r.read_exact(&mut head).is_ok() {
                let n = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
                let from = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
                if n > 4096 * 4096 * 3 / 2 + 8 {
                    break;
                }
                let mut body = vec![0u8; n];
                if r.read_exact(&mut body).is_err() {
                    break;
                }
                if let Some(d) = parse(head[8], &body) {
                    on(from, head[8], d);
                }
            }
        });
        Ok(Sandbox { tx, lost: Default::default(), _job: job })
    }

    pub fn push(&self, from: u32, kind: u8, key: bool, data: Vec<u8>) {
        let mut lost = self.lost.lock().unwrap_or_else(|e| e.into_inner());
        if lost.contains(&(from, kind)) && !key {
            return;
        }
        if self.tx.try_send((from, kind, key, data)).is_ok() {
            lost.remove(&(from, kind));
        } else if matches!(kind, 1 | 2) {
            lost.insert((from, kind));
        }
    }

    /// Esquece uma origem que parou de transmitir.
    pub fn end(&self, from: u32, kind: u8) {
        let _ = self.tx.try_send((from, kind, false, vec![]));
    }

    /// Resultado das tentativas de fuga, para os testes.
    pub fn probe(file: &str) -> Result<String, String> {
        let mut c = spawn(&format!("probe \"{file}\"")).map_err(|e| e.to_string())?;
        let mut s = String::new();
        c.stdout.read_to_string(&mut s).map_err(|e| e.to_string())?;
        Ok(s.trim().to_string())
    }
}
