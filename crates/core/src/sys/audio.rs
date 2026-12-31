//! Windows Core Audio. Every COM interface stays on its creating thread.
use super::process::on_com_thread;
use crate::audio::{Channel, Defaults, Output, Snapshot};
use anyhow::{Context as _, Result, ensure};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{Endpoints::IAudioEndpointVolume, *};
use windows::Win32::System::Com::{
    CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ,
    StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR};

fn take(s: PWSTR) -> Result<String> {
    ensure!(!s.is_null(), "empty audio identifier");
    // SAFETY: GetId, GetSessionInstanceIdentifier and PropVariantToStringAlloc
    // return terminated strings owned by the caller, including on conversion failure.
    unsafe {
        let text = s.to_string();
        CoTaskMemFree(Some(s.as_ptr().cast_const().cast()));
        Ok(text?)
    }
}
fn enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: caller has initialized COM. The typed result owns a reference.
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
}
fn name(device: &IMMDevice) -> Result<String> {
    // SAFETY: The property store initializes a PROPVARIANT. Release the
    // variant once even when no display name can be converted.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        let mut v = store.GetValue(&PKEY_Device_FriendlyName)?;
        let text = PropVariantToStringAlloc(&v);
        PropVariantClear(&mut v)?;
        take(text?)
    }
}
pub fn connected() -> Result<Vec<(String, String)>> {
    on_com_thread(|| {
        let e = enumerator()?;
        let mut endpoints = Vec::new();
        // SAFETY: only enumerate active render endpoints on this COM thread.
        // No volume/session queries are needed for recommendation rules.
        unsafe {
            let devices = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..devices.GetCount()? {
                let device = devices.Item(i)?;
                let id = take(device.GetId()?)?;
                endpoints.push((
                    crate::audio::key(&id, None),
                    name(&device).unwrap_or_else(|_| format!("#{}", i + 1)),
                ));
            }
        }
        Ok(endpoints)
    })
}
fn default_id(e: &IMMDeviceEnumerator, role: ERole) -> Result<String> {
    // SAFETY: both interfaces are local to this apartment.
    take(unsafe { e.GetDefaultAudioEndpoint(eRender, role)?.GetId()? })
}
fn defaults(e: &IMMDeviceEnumerator) -> Result<Defaults> {
    Ok(Defaults {
        console: default_id(e, eConsole)?,
        media: default_id(e, eMultimedia)?,
    })
}
pub fn scan() -> Result<Snapshot> {
    on_com_thread(|| {
        let e = enumerator()?;
        // SAFETY: Active render endpoints only. All handles remain valid
        // throughout this enumeration. A removed device is skipped.
        unsafe {
            let devices = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let mut out = Snapshot {
                defaults: defaults(&e).ok(),
                ..Default::default()
            };
            for i in 0..devices.GetCount()? {
                let Ok(d) = devices.Item(i) else { continue };
                let id = take(d.GetId()?)?;
                let label = name(&d).unwrap_or_else(|_| id.clone());
                out.outputs.push(Output {
                    id: id.clone(),
                    name: label,
                });
                if !out.defaults.as_ref().is_some_and(|def| def.media == id) {
                    continue;
                }
                if let Ok(volume) = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                    && let Ok(v) = volume.GetMasterVolumeLevelScalar()
                {
                    out.channels.push(Channel {
                        key: crate::audio::key(&id, None),
                        name: String::new(),
                        level: v,
                    });
                }
                let Ok(mgr) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    continue;
                };
                let list = mgr.GetSessionEnumerator()?;
                for index in 0..list.GetCount()? {
                    let Ok(session) = list.GetSession(index) else {
                        continue;
                    };
                    let Ok(info) = session.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    if info.GetState()? == AudioSessionStateExpired {
                        continue;
                    }
                    let Ok(instance) = info
                        .GetSessionInstanceIdentifier()
                        .map_err(anyhow::Error::from)
                        .and_then(take)
                    else {
                        continue;
                    };
                    let Ok(v) = session
                        .cast::<ISimpleAudioVolume>()
                        .and_then(|vol| vol.GetMasterVolume())
                    else {
                        continue;
                    };
                    let pid = info.GetProcessId().unwrap_or(0);
                    let label =
                        super::process::image_name(pid).unwrap_or_else(|| format!("PID {pid}"));
                    out.channels.push(Channel {
                        key: crate::audio::key(&id, Some(&instance)),
                        name: label,
                        level: v,
                    });
                }
            }
            Ok(out)
        }
    })
}

// IPolicyConfig is an optional Windows implementation detail. Request
// this exact IID only and fail closed on Windows versions without it.
#[derive(Clone)]
#[repr(transparent)]
struct Policy(IUnknown);
#[repr(C)]
struct PolicyTable {
    base: IUnknown_Vtbl,
    formats_periods_modes_properties: [usize; 10],
    set_default: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, ERole) -> HRESULT,
}
// SAFETY: Policy is a transparent owning COM pointer. PolicyTable is the
// prefix through SetDefaultEndpoint for the Windows IPolicyConfig IID.
unsafe impl Interface for Policy {
    type Vtable = PolicyTable;
    const IID: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
}
pub fn switch(expected: &Defaults, desired: &Defaults) -> Result<()> {
    on_com_thread(|| {
        let e = enumerator()?;
        ensure!(defaults(&e)? == *expected, "default endpoint changed");
        // SAFETY: this CLSID is the Windows policy client. Request only
        // Policy::IID. Endpoints and roles were enumerated in this process.
        let policy: Policy = unsafe {
            CoCreateInstance(
                &GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9),
                None,
                CLSCTX_ALL,
            )?
        };
        let set = |role: ERole, id: &str| -> Result<()> {
            let text = HSTRING::from(id);
            // SAFETY: The typed interface and UTF-16 buffer live until return.
            unsafe {
                (policy.vtable().set_default)(policy.as_raw(), PCWSTR(text.as_ptr()), role).ok()?;
            }
            Ok(())
        };
        let apply = |from: &Defaults, to: &Defaults| -> Result<()> {
            for (role, before, after) in [
                (eConsole, &from.console, &to.console),
                (eMultimedia, &from.media, &to.media),
            ] {
                let current = default_id(&e, role)?;
                if &current != after {
                    ensure!(&current == before, "audio output changed");
                    set(role, after)?;
                }
            }
            ensure!(defaults(&e)? == *to, "could not verify audio output");
            Ok(())
        };
        if let Err(err) = apply(expected, desired) {
            let _ = apply(desired, expected);
            return Err(err);
        }
        Ok(())
    })
}

/// Snapshot non-default endpoints too so a scene preview can show
/// the volume that will be changed after switching playback devices.
pub fn levels() -> Result<Vec<(String, u32)>> {
    on_com_thread(|| {
        let e = enumerator()?;
        let mut levels = Vec::new();
        // SAFETY: endpoint and volume interfaces are created and dropped
        // on this COM thread. Id strings are released by take.
        unsafe {
            let devices = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..devices.GetCount()? {
                let Ok(d) = devices.Item(i) else {
                    continue;
                };
                if let Ok(id) = take(d.GetId()?)
                    && let Ok(v) = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                    && let Ok(value) = v.GetMasterVolumeLevelScalar()
                {
                    levels.push((crate::audio::key(&id, None), value.to_bits()));
                }
            }
        }
        Ok(levels)
    })
}

pub fn volume(key: &str, expected: f32, value: f32) -> Result<f32> {
    on_com_thread(|| {
        let e = enumerator()?;
        // SAFETY: All COM objects are held on this thread. A null event
        // context is documented for both setters. Match by endpoint and
        // session instance, not by transient display name or process ID.
        unsafe {
            let device = e.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let id = take(device.GetId()?)?;
            if crate::audio::key(&id, None) == key {
                let v: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
                ensure!(
                    v.GetMasterVolumeLevelScalar()?.to_bits() == expected.to_bits(),
                    "output volume changed"
                );
                v.SetMasterVolumeLevelScalar(value, std::ptr::null())?;
                return Ok(v.GetMasterVolumeLevelScalar()?);
            }
            let mgr: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let list = mgr.GetSessionEnumerator()?;
            for i in 0..list.GetCount()? {
                let Ok(s) = list.GetSession(i) else { continue };
                let info: IAudioSessionControl2 = s.cast()?;
                let instance = take(info.GetSessionInstanceIdentifier()?)?;
                if crate::audio::key(&id, Some(&instance)) != key {
                    continue;
                }
                let v: ISimpleAudioVolume = s.cast()?;
                ensure!(
                    v.GetMasterVolume()?.to_bits() == expected.to_bits(),
                    "session volume changed"
                );
                v.SetMasterVolume(value, std::ptr::null())?;
                return Ok(v.GetMasterVolume()?);
            }
        }
        Err(anyhow::anyhow!("session ended")).context("refresh audio")
    })
}
