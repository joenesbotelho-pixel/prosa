//! H.264 pelo decodificador do próprio Windows (Media Foundation).
use std::mem::ManuallyDrop;
use windows::core::{Interface, Result};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

const MAX_SIDE: u32 = 4096;

pub struct H264 {
    mft: IMFTransform,
    /// Largura, altura visíveis e passo e altura do buffer.
    shape: Option<(u32, u32, usize, usize)>,
    time: i64,
}

impl H264 {
    pub fn new() -> Result<Self> {
        // SAFETY: COM e Media Foundation são iniciados nesta thread, que é a única a usar o objeto.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let mft: IMFTransform = CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(a) = mft.GetAttributes() {
                let _ = a.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            mft.SetInputType(0, &t, 0)?;
            let mut d = H264 { mft, shape: None, time: 0 };
            d.choose_output()?;
            d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            Ok(d)
        }
    }

    unsafe fn choose_output(&mut self) -> Result<()> {
        for i in 0.. {
            let t = self.mft.GetOutputAvailableType(0, i)?;
            if t.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12 {
                continue;
            }
            self.mft.SetOutputType(0, &t, 0)?;
            let size = t.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
            let (cw, ch) = ((size >> 32) as u32, size as u32);
            let stride = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(cw);
            // O codificador arredonda para múltiplos de 16; esta é a área que aparece.
            let mut area = MFVideoArea::default();
            let raw = std::slice::from_raw_parts_mut(&mut area as *mut _ as *mut u8, size_of::<MFVideoArea>());
            let (w, h) = match t.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, raw, None) {
                Ok(()) if area.Area.cx > 0 && area.Area.cy > 0 => (area.Area.cx as u32, area.Area.cy as u32),
                _ => (cw, ch),
            };
            let ok = w <= cw && h <= ch && cw <= MAX_SIDE && ch <= MAX_SIDE && stride >= cw && stride <= 2 * MAX_SIDE;
            self.shape = (ok && w >= 2 && h >= 2).then_some((w & !1, h & !1, stride as usize, ch as usize));
            return Ok(());
        }
        Ok(())
    }

    /// Entrega cada quadro pronto como (largura, altura, NV12 sem sobras).
    pub fn decode(&mut self, data: &[u8], mut on_frame: impl FnMut(u32, u32, &[u8])) -> Result<()> {
        // SAFETY: os ponteiros vêm de Lock e só são usados até Unlock, dentro do tamanho informado.
        unsafe {
            let buf = MFCreateMemoryBuffer(data.len() as u32)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            buf.Unlock()?;
            buf.SetCurrentLength(data.len() as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&buf)?;
            self.time += 1;
            s.SetSampleTime(self.time * 10_000)?;
            self.mft.ProcessInput(0, &s, 0)?;

            loop {
                let need = self.mft.GetOutputStreamInfo(0)?.cbSize.max(1);
                let out = MFCreateSample()?;
                out.AddBuffer(&MFCreateMemoryBuffer(need)?)?;
                let mut o = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(Some(out)), ..Default::default() }];
                let r = self.mft.ProcessOutput(0, &mut o, &mut 0);
                let sample = ManuallyDrop::take(&mut o[0].pSample);
                drop(ManuallyDrop::take(&mut o[0].pEvents));
                match r {
                    Ok(()) => {}
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        self.choose_output()?;
                        continue;
                    }
                    Err(e) => return Err(e),
                }
                let (Some(sample), Some((w, h, stride, rows))) = (sample, self.shape) else { continue };
                let b = sample.ConvertToContiguousBuffer()?;
                let (mut p, mut n) = (std::ptr::null_mut(), 0u32);
                b.cast::<IMFMediaBuffer>()?.Lock(&mut p, None, Some(&mut n))?;
                let src = std::slice::from_raw_parts(p, n as usize);
                if src.len() >= stride * rows + stride * (h as usize / 2) {
                    let mut nv12 = Vec::with_capacity((w * h) as usize * 3 / 2);
                    for y in 0..h as usize {
                        nv12.extend_from_slice(&src[y * stride..][..w as usize]);
                    }
                    for y in 0..h as usize / 2 {
                        nv12.extend_from_slice(&src[(rows + y) * stride..][..w as usize]);
                    }
                    on_frame(w, h, &nv12);
                }
                b.Unlock()?;
            }
        }
    }
}
