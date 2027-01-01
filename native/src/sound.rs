//! Windows' sound devices: which there are, which are in use, and changing that.
use crate::apo_device;
use windows::{
    Win32::{
        Devices::FunctionDiscovery::{PKEY_Device_DeviceDesc, PKEY_DeviceInterface_FriendlyName},
        Foundation::PROPERTYKEY,
        Media::Audio::{
            AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, EDataFlow, ERole, Endpoints::{IAudioEndpointVolume, IAudioMeterInformation},
            IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, PKEY_AudioEndpoint_FormFactor, eCapture, eCommunications,
            eConsole, eMultimedia, eRender,
        },
        System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
            STGM_READ,
        },
    },
    core::{GUID, HSTRING, PCWSTR, Result},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Headset,
    Headphones,
    Speakers,
    Screen,
    Microphone,
    /// Made by a program, not something to plug in.
    Virtual,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    /// "Speakers"
    pub name: String,
    /// "Realtek(R) Audio"
    pub maker: String,
    pub kind: Kind,
    /// Equalizer APO is switched on for it: the system-wide equalizer, or the voice changer.
    pub equalizer: bool,
}

impl Device {
    /// "Speakers (Realtek(R) Audio)", the way Windows writes it.
    pub fn label(&self) -> String {
        if self.maker.is_empty() { self.name.clone() } else { format!("{} ({})", self.name, self.maker) }
    }

    /// An end of VB-CABLE: nothing to listen with, and silent as a microphone unless a program
    /// plays into it.
    pub fn is_cable(&self) -> bool {
        is_cable(&self.name)
    }

    /// The part of the id that names the device in the registry: "{58e8a8a1-…}".
    pub fn guid(&self) -> &str {
        self.id.rsplit('.').next().unwrap_or_default()
    }
}

fn is_cable(name: &str) -> bool {
    name.to_lowercase().starts_with("cable ")
}

/// The connected devices and the ones Windows uses, by id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub output: Option<String>,
    pub input: Option<String>,
    /// Windows can keep another microphone for calls.
    pub calls: Option<String>,
}

impl Sound {
    pub fn listening(&self) -> Option<&Device> {
        self.outputs.iter().find(|d| Some(&d.id) == self.output.as_ref())
    }
    pub fn speaking(&self) -> Option<&Device> {
        self.inputs.iter().find(|d| Some(&d.id) == self.input.as_ref())
    }
    /// The microphone for calls, if it is not the one for everything else.
    pub fn calling(&self) -> Option<&Device> {
        self.inputs.iter().find(|d| Some(&d.id) == self.calls.as_ref() && self.calls != self.input)
    }
}

/// COM for this thread. Everything made with it must be dropped before it.
pub(crate) struct Com(bool);

impl Com {
    pub(crate) fn new() -> Com {
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn id(d: &IMMDevice) -> Result<String> {
    unsafe {
        let p = d.GetId()?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0.cast()));
        Ok(s?)
    }
}

/// Windows numbers screens: "3 - LG ULTRAWIDE".
fn plain(name: String) -> String {
    match name.split_once(" - ") {
        Some((n, rest)) if !n.is_empty() && !rest.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => rest.into(),
        _ => name,
    }
}

fn unnumbered(maker: &str) -> Option<&str> {
    let (n, rest) = maker.split_once("- ")?;
    (!n.is_empty() && !rest.is_empty() && n.bytes().all(|c| c.is_ascii_digit())).then_some(rest)
}

fn kind(form: u32, input: bool, name: &str, maker: &str) -> Kind {
    let text = format!("{name} {maker}").to_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| text.contains(w));
    if !input && says(&["inzone h9 ii - game"]) { return Kind::Headphones; }
    let hyperx = says(&["hyperx"]);
    // HyperX names the sound of some real headsets "Virtual Surround Sound".
    let surround = hyperx && says(&["virtual surround"]);
    if is_cable(name) || (says(&["virtual", "voicemeeter"]) && !surround) {
        return Kind::Virtual;
    }
    // QuadCast, SoloCast, DuoCast, ProCast: microphones on a stand, some with a headphone socket.
    let stand = hyperx && says(&["cast"]);
    // EndpointFormFactor: 3 headphones, 5 headset, 6 handset, 9 HDMI or DisplayPort.
    if !stand && (matches!(form, 5 | 6) || hyperx || says(&["headset", "g733", "hands-free"])) {
        return Kind::Headset;
    }
    match (input, form) {
        (true, _) => Kind::Microphone,
        (_, 3) => Kind::Headphones,
        (_, 9) => Kind::Screen,
        _ => Kind::Speakers,
    }
}

fn list(all: &IMMDeviceEnumerator, flow: EDataFlow) -> Result<Vec<Device>> {
    let input = flow == eCapture;
    let mut found = vec![];
    unsafe {
        let devices = all.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        for i in 0..devices.GetCount()? {
            // One that was unplugged just now is left out.
            let Ok(d) = devices.Item(i) else { continue };
            let (Ok(id), Ok(store)) = (id(&d), d.OpenPropertyStore(STGM_READ)) else { continue };
            let text = |key: &PROPERTYKEY| store.GetValue(key).map(|v| v.to_string()).unwrap_or_default();
            let (name, maker) = (plain(text(&PKEY_Device_DeviceDesc)), text(&PKEY_DeviceInterface_FriendlyName));
            let form = store.GetValue(&PKEY_AudioEndpoint_FormFactor).ok().and_then(|v| u32::try_from(&v).ok());
            let mut d = Device { id, kind: kind(form.unwrap_or(1), input, &name, &maker), name, maker, equalizer: false };
            d.equalizer = apo_device::is_on(d.guid());
            found.push(d);
        }
    }
    // "2- Yeti Orb" is what Windows writes after a device was plugged in elsewhere.
    let short: Vec<Option<String>> = found.iter().map(|d| unnumbered(&d.maker).map(Into::into)).collect();
    for (i, s) in short.into_iter().enumerate() {
        if let Some(s) = s && !found.iter().any(|d| d.name == found[i].name && d.maker == s) {
            found[i].maker = s;
        }
    }
    Ok(found)
}

fn default(all: &IMMDeviceEnumerator, flow: EDataFlow, role: ERole) -> Option<String> {
    id(&unsafe { all.GetDefaultAudioEndpoint(flow, role) }.ok()?).ok()
}

/// A quick look at which devices there are and which are in use, to see whether `read` is worth
/// its time. For one thread of its own.
pub struct Watch {
    // Dropped in this order.
    all: IMMDeviceEnumerator,
    _com: Com,
}

impl Watch {
    pub fn new() -> Option<Watch> {
        let com = Com::new();
        Some(Watch { all: enumerator().ok()?, _com: com })
    }

    /// Differs whenever a device came, went, or was chosen.
    pub fn look(&self) -> Vec<String> {
        let mut ids = vec![default(&self.all, eCapture, eCommunications).unwrap_or_default()];
        for flow in [eRender, eCapture] {
            ids.push(default(&self.all, flow, eConsole).unwrap_or_default());
            let Ok(devices) = (unsafe { self.all.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }) else { continue };
            let count = unsafe { devices.GetCount() }.unwrap_or(0);
            ids.extend((0..count).filter_map(|i| id(&unsafe { devices.Item(i) }.ok()?).ok()));
        }
        ids
    }
}

/// Everything as it is now. Takes a few milliseconds; not for the window's thread.
pub fn read() -> Option<Sound> {
    let _com = Com::new();
    let all = enumerator().ok()?;
    Some(Sound {
        outputs: list(&all, eRender).ok()?,
        inputs: list(&all, eCapture).ok()?,
        output: default(&all, eRender, eConsole),
        input: default(&all, eCapture, eConsole),
        calls: default(&all, eCapture, eCommunications),
    })
}

#[allow(non_snake_case)]
mod policy {
    use windows::{
        Win32::Media::Audio::ERole,
        core::{HRESULT, IUnknown, IUnknown_Vtbl, PCWSTR, interface},
    };

    /// What Windows' own sound settings use to change the device. Microsoft does not document it,
    /// but it has been the same since Windows 7. Only the last method is used here.
    #[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub unsafe trait IPolicyConfig: IUnknown {
        fn GetMixFormat(&self) -> HRESULT;
        fn GetDeviceFormat(&self) -> HRESULT;
        fn ResetDeviceFormat(&self) -> HRESULT;
        fn SetDeviceFormat(&self) -> HRESULT;
        fn GetProcessingPeriod(&self) -> HRESULT;
        fn SetProcessingPeriod(&self) -> HRESULT;
        fn GetShareMode(&self) -> HRESULT;
        fn SetShareMode(&self) -> HRESULT;
        fn GetPropertyValue(&self) -> HRESULT;
        fn SetPropertyValue(&self) -> HRESULT;
        pub fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
    }
}
use policy::IPolicyConfig;

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const ROLES: [ERole; 3] = [eConsole, eMultimedia, eCommunications];

fn set(id: &str, role: ERole) -> Result<()> {
    unsafe {
        let p: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
        p.SetDefaultEndpoint(PCWSTR(HSTRING::from(id).as_ptr()), role).ok()
    }
}

/// Make a device the one Windows uses, for everything including calls.
pub fn use_device(id: &str) -> std::result::Result<(), String> {
    let _com = Com::new();
    ROLES.iter().try_for_each(|&r| set(id, r)).map_err(|e| format!("Windows did not change the sound device: {e}"))
}

/// A part of one device. The caller holds a `Com`.
pub(crate) fn activate<T: windows::core::Interface>(id: &str) -> Result<T> {
    unsafe { enumerator()?.GetDevice(&HSTRING::from(id))?.Activate(CLSCTX_ALL, None) }
}

/// Whether this device is muted.
pub fn muted(id: &str) -> Option<bool> {
    let _com = Com::new();
    Some(Volume::open(id).ok()?.read().ok()?.1)
}

/// Whether the microphone Windows uses is muted.
pub fn microphone_muted() -> Option<bool> {
    let _com = Com::new();
    let id = default(&enumerator().ok()?, eCapture, eConsole)?;
    Some(Volume::open(&id).ok()?.read().ok()?.1)
}

/// Bound to one exact endpoint for its lifetime. Never fall back to the default
/// device if the requested one disappears while a slider is being dragged.
pub struct Volume {
    volume: IAudioEndpointVolume,
    _com: Com,
}

impl Volume {
    pub fn open(id: &str) -> Result<Self> {
        let com = Com::new();
        let device = unsafe { enumerator()?.GetDevice(&HSTRING::from(id))? };
        let volume = unsafe { device.Activate(CLSCTX_ALL, None)? };
        Ok(Self { volume, _com: com })
    }

    pub fn read(&self) -> Result<(i32, bool)> {
        unsafe {
            let level = self.volume.GetMasterVolumeLevelScalar()?;
            Ok(((level * 100.).round() as i32, self.volume.GetMute()?.as_bool()))
        }
    }

    pub fn level(&self, percent: i32) -> Result<()> {
        unsafe { self.volume.SetMasterVolumeLevelScalar(percent.clamp(0, 100) as f32 / 100., std::ptr::null()) }
    }

    pub fn mute(&self, muted: bool) -> Result<()> {
        unsafe { self.volume.SetMute(muted, std::ptr::null()) }
    }
}

/// How loud a microphone is right now, 0 to 1, as programs hear it. Windows measures only while
/// some program listens. This does not listen itself.
pub struct Meter {
    // Dropped in this order.
    meter: IAudioMeterInformation,
    _com: Com,
}

impl Meter {
    pub fn new(id: &str) -> Option<Meter> {
        let com = Com::new();
        let meter = unsafe { enumerator().ok()?.GetDevice(&HSTRING::from(id)).ok()?.Activate(CLSCTX_ALL, None).ok()? };
        Some(Meter { meter, _com: com })
    }

    pub fn level(&self) -> f32 {
        unsafe { self.meter.GetPeakValue() }.unwrap_or(0.)
    }
}

/// Whether Windows can open a device at all. Nothing is played or recorded.
pub fn opens(guid: &str) -> bool {
    let _com = Com::new();
    let kind = if apo_device::is_microphone(guid) { 1 } else { 0 };
    let test = || unsafe {
        let d = enumerator()?.GetDevice(&HSTRING::from(format!("{{0.0.{kind}.00000000}}.{guid}")))?;
        let client: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        let result = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, format, None);
        CoTaskMemFree(Some(format.cast()));
        result
    };
    test().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_of_devices() {
        let k = |form, input, name, maker| kind(form, input, name, maker);
        assert_eq!(k(1, false, "Speakers", "Realtek(R) Audio"), Kind::Speakers);
        assert_eq!(k(1, false, "Speakers", "HyperX Cloud III Wireless"), Kind::Headset);
        assert_eq!(k(1, false, "Speakers", "G733 Gaming Headset"), Kind::Headset);
        assert_eq!(k(9, false, "3 - LG ULTRAWIDE", "AMD High Definition Audio Device"), Kind::Screen);
        assert_eq!(k(1, false, "CABLE Input", "VB-Audio Virtual Cable"), Kind::Virtual);
        assert_eq!(k(4, true, "Microphone", "Realtek(R) Audio"), Kind::Microphone);
        assert_eq!(k(1, true, "Line In", "Realtek(R) Audio"), Kind::Microphone);
        assert_eq!(k(4, true, "Microphone", "HyperX Cloud III Wireless"), Kind::Headset);
        for maker in ["HyperX QuadCast S", "HyperX SoloCast", "HyperX DuoCast"] {
            assert_eq!(k(4, true, "Microphone", maker), Kind::Microphone);
        }
        assert_eq!(k(3, false, "Headphones", "HyperX QuadCast S"), Kind::Headphones);
        assert_eq!(k(5, false, "Headset", "HyperX Virtual Surround Sound"), Kind::Headset);
        assert_eq!(k(1, false, "Speakers", "Some Virtual Audio Device"), Kind::Virtual);
    }

    #[test]
    fn names_and_ids() {
        assert_eq!(unnumbered("2- Yeti Orb"), Some("Yeti Orb"));
        assert_eq!((unnumbered("USB- Audio"), unnumbered("Yeti Orb"), unnumbered("2- ")), (None, None, None));
        for (windows, shown) in [("3 - LG ULTRAWIDE", "LG ULTRAWIDE"), ("Line - In", "Line - In"), ("2 - ", "2 - ")] {
            assert_eq!(plain(windows.into()), shown);
        }
        let d = Device {
            id: "{0.0.0.00000000}.{58e8a8a1-98e1-4e4e-883b-0b15bb81f827}".into(),
            name: "Speakers".into(),
            maker: "Realtek(R) Audio".into(),
            kind: Kind::Speakers,
            equalizer: false,
        };
        assert_eq!(d.guid(), "{58e8a8a1-98e1-4e4e-883b-0b15bb81f827}");
        assert_eq!(d.label(), "Speakers (Realtek(R) Audio)");
        assert!(!d.is_cable());
        assert!(is_cable("CABLE In 16ch") && is_cable("CABLE Output"));
    }

    /// Needs sound devices. Choosing the device that is in use already changes nothing.
    /// `cargo test -- --ignored windows_takes`
    #[test]
    #[ignore]
    fn windows_takes_the_device_it_has_already() {
        let s = read().unwrap();
        println!("{s:#?}");
        let w = Watch::new().unwrap();
        let seen = w.look();
        assert_eq!(seen.len(), 2 + s.outputs.len() + s.inputs.len());
        assert_eq!(Some(&seen[0]), s.output.as_ref());
        let each = || {
            let _com = Com::new();
            let all = enumerator().unwrap();
            [eRender, eCapture].map(|f| ROLES.map(|r| default(&all, f, r)))
        };
        let before = each();
        {
            let _com = Com::new();
            for flow in &before {
                for (id, role) in flow.iter().zip(ROLES) {
                    id.iter().for_each(|id| set(id, role).unwrap());
                }
            }
        }
        assert_eq!(before, each());
        assert!(opens(s.listening().unwrap().guid()));
        if let Some(m) = s.speaking() {
            assert!(apo_device::is_microphone(m.guid()));
            assert!((0. ..=1.).contains(&Meter::new(&m.id).unwrap().level()));
        }
        assert!(!opens("{00000000-0000-0000-0000-000000000000}"));
    }
}
