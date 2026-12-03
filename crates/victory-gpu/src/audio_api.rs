//! The sound of this process muted or not: every audio session of the default output device that
//! belongs to this process (the title's sound reaches Windows through WASAPI and XAudio2 like a
//! PC game's) has its session volume muted, as the volume mixer would. Other programs are left
//! alone. Used by the free roam mode while the story's start plays behind its curtain.

use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eConsole,
    eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::Interface;

/// What [`set_muted`] found: sessions of ours, those muted after the call, and the loudest peak
/// (0..1) the sessions' meters showed just before.
#[derive(Debug, Default, Clone, Copy)]
pub struct Sessions {
    pub ours: u32,
    pub muted: u32,
    pub peak: f32,
}

/// Mutes (or unmutes) this process's sessions on the default output device.
pub fn set_muted(mute: bool) -> windows::core::Result<Sessions> {
    let pid = std::process::id();
    let mut out = Sessions::default();
    // SAFETY: plain COM calls on interfaces we hold; COM is set up for this thread first (an
    // error that it already is, in another mode, is fine: the calls work in either).
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        for k in 0..sessions.GetCount()? {
            let Ok(control) = sessions.GetSession(k) else { continue };
            let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
            if control2.GetProcessId().ok() != Some(pid) {
                continue;
            }
            out.ours += 1;
            if let Ok(meter) = control.cast::<IAudioMeterInformation>() {
                if let Ok(p) = meter.GetPeakValue() {
                    out.peak = out.peak.max(p);
                }
            }
            if let Ok(volume) = control.cast::<ISimpleAudioVolume>() {
                if volume.SetMute(mute, std::ptr::null()).is_ok() && volume.GetMute().is_ok_and(|m| m.as_bool()) {
                    out.muted += 1;
                }
            }
        }
    }
    Ok(out)
}
