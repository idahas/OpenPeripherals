//! The voice changer as an add-on for Equalizer APO, which calls it inside Windows' audio service
//! for every microphone it is switched on for. Programs get the finished voice from the
//! microphone they already use.
//!
//! Equalizer APO loads add-ons through the old VST 2 interface. Only the few parts it uses are
//! described here, from what it calls.
mod dsp;
#[allow(dead_code)]
#[path = "../../src/eq.rs"]
mod eq;
#[allow(dead_code)]
#[path = "../../src/model.rs"]
mod model;
#[path = "../../src/resample.rs"]
mod resample;
#[allow(dead_code)]
#[path = "../../src/ring.rs"]
mod ring;

use dsp::{BLOCK, Chain, Params, RATE};
use model::{PARTS, VoicePreset, VoiceSettings};
use resample::Resampler;
use ring::{Reader, Ring};
use std::{
    collections::VecDeque,
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
};

/// What Equalizer APO reads and calls. The order and sizes are fixed.
#[repr(C)]
pub struct Effect {
    magic: i32,
    dispatcher: extern "C" fn(*mut Effect, i32, i32, isize, *mut c_void, f32) -> isize,
    process: extern "C" fn(*mut Effect, *const *const f32, *const *mut f32, i32),
    set_parameter: extern "C" fn(*mut Effect, i32, f32),
    get_parameter: extern "C" fn(*mut Effect, i32) -> f32,
    programs: i32,
    parameters: i32,
    inputs: i32,
    outputs: i32,
    flags: i32,
    reserved: [isize; 2],
    delay: i32,
    old: [i32; 2],
    ratio: f32,
    object: *mut Addon,
    user: *mut c_void,
    id: i32,
    version: i32,
    process_replacing: extern "C" fn(*mut Effect, *const *const f32, *const *mut f32, i32),
    process_double: extern "C" fn(*mut Effect, *const *const f64, *const *mut f64, i32),
    future: [u8; 56],
}

const MAGIC: i32 = i32::from_be_bytes(*b"VstP");
/// The sound is written over the output, not added to it.
const REPLACES: i32 = 1 << 4;

const CLOSE: i32 = 1;
const PARAMETER_NAME: i32 = 8;
const SAMPLE_RATE: i32 = 10;
const ON_OFF: i32 = 12;
const EFFECT_NAME: i32 = 45;
const VENDOR: i32 = 47;
const PRODUCT: i32 = 48;
const INTERFACE_VERSION: i32 = 58;

/// The names in the line the app writes for Equalizer APO, in this order.
const NAMES: [&str; 4] = ["Preset", "Pitch", "Level", "Denoise"];
/// After those the parts of a voice of one's own, and then whether the soundboard is heard.
const BOARD: usize = NAMES.len() + PARTS.len();
/// Added later, so they stand at the end.
const MORE: [&str; 2] = ["Compress", "Deess"];
const COUNT: usize = BOARD + 1 + MORE.len();
type Values = [f32; COUNT];

fn name(i: usize) -> &'static str {
    NAMES.iter().chain(&PARTS).chain(&["Board"]).chain(&MORE).nth(i).copied().unwrap_or_default()
}

/// One microphone channel.
struct Addon {
    rate: u32,
    values: Values,
    run: Option<Run>,
}

fn params(values: &Values) -> Params {
    let v = VoiceSettings::default();
    let number = |i: usize, low: f32, high: f32| if values[i].is_finite() { values[i].round().clamp(low, high) } else { low };
    Params {
        preset: VoicePreset::ALL.get(number(0, 0., 255.) as usize).copied().unwrap_or(v.preset),
        pitch: number(1, -12., 12.) as i8,
        level: number(2, 0., 200.) as u8,
        denoise: number(3, 0., 1.) == 1.,
        parts: std::array::from_fn(|i| number(NAMES.len() + i, 0., 100.) as u8),
        compress: number(BOARD + 1, 0., 100.) as u8,
        deess: number(BOARD + 2, 0., 100.) as u8,
    }
}

/// Any number of samples in, the same number out, processed in whole blocks at 48 kHz.
struct Run {
    chain: Chain,
    board: Option<Reader>,
    to_48k: Resampler,
    back: Resampler,
    block: [f32; BLOCK],
    filled: usize,
    out: VecDeque<f32>,
}

impl Run {
    fn new(rate: u32, p: Params, board: Option<Reader>) -> Run {
        // Enough in reserve that a block is always finished before its sound is needed.
        let reserve = (BLOCK as u64 * rate as u64 / RATE as u64) as usize + if rate == RATE { 0 } else { 8 };
        let mut out = VecDeque::with_capacity(reserve * 4 + 4096);
        out.resize(reserve, 0.);
        Run {
            chain: Chain::new(p),
            board,
            to_48k: Resampler::new(rate, RATE),
            back: Resampler::new(RATE, rate),
            block: [0.; BLOCK],
            filled: 0,
            out,
        }
    }

    fn one(&mut self, x: f32) -> f32 {
        let Run { chain, board, to_48k, back, block, filled, out } = self;
        to_48k.push(x, |y| {
            block[*filled] = y;
            *filled += 1;
            if *filled == BLOCK {
                *filled = 0;
                chain.process(block);
                if let Some(b) = board {
                    b.mix(block);
                    block.iter_mut().for_each(|y| *y = dsp::limit(*y));
                }
                block.iter().for_each(|&y| back.push(y, |z| out.push_back(z)));
            }
        });
        out.pop_front().unwrap_or(0.)
    }
}

impl Addon {
    fn start(&mut self) {
        // Opened here and not while sound is running, which must never wait for a disk.
        let board = (self.values[BOARD] == 1.).then(|| Ring::open(&board_file())).flatten().map(Reader::new);
        self.run = Some(Run::new(self.rate, params(&self.values), board));
    }
}

#[cfg(not(test))]
fn board_file() -> std::path::PathBuf {
    ring::path()
}

#[cfg(test)]
fn board_file() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("op-addon-{}/board.bin", std::process::id()))
}

/// Copies text and the zero after it. Equalizer APO has room for 256 characters.
fn write(to: *mut c_void, text: &str) -> isize {
    if to.is_null() {
        return 0;
    }
    unsafe {
        ptr::copy_nonoverlapping(text.as_ptr(), to.cast(), text.len());
        *to.cast::<u8>().add(text.len()) = 0;
    }
    1
}

/// # Safety
/// `e` comes from `VSTPluginMain` and was not closed.
unsafe fn addon<'a>(e: *mut Effect) -> &'a mut Addon {
    unsafe { &mut *(*e).object }
}

extern "C" fn dispatcher(e: *mut Effect, code: i32, index: i32, value: isize, to: *mut c_void, number: f32) -> isize {
    let work = || match code {
        CLOSE => {
            unsafe {
                drop(Box::from_raw((*e).object));
                drop(Box::from_raw(e));
            }
            1
        }
        PARAMETER_NAME => write(to, name(index as usize)),
        SAMPLE_RATE => {
            let a = unsafe { addon(e) };
            a.rate = if (8000. ..=768000.).contains(&number) { number as u32 } else { RATE };
            if a.run.is_some() {
                a.start();
            }
            1
        }
        ON_OFF => {
            let a = unsafe { addon(e) };
            if value == 0 { a.run = None } else { a.start() }
            1
        }
        EFFECT_NAME | PRODUCT => write(to, "OpenPeripherals voice"),
        VENDOR => write(to, "OpenPeripherals"),
        INTERFACE_VERSION => 2400,
        _ => 0,
    };
    catch_unwind(AssertUnwindSafe(work)).unwrap_or(0)
}

extern "C" fn set_parameter(e: *mut Effect, i: i32, v: f32) {
    let work = || {
        let a = unsafe { addon(e) };
        if let Some(x) = a.values.get_mut(i as usize) {
            *x = v;
            if let Some(r) = &mut a.run {
                r.chain.set(params(&a.values));
            }
        }
    };
    let _ = catch_unwind(AssertUnwindSafe(work));
}

extern "C" fn get_parameter(e: *mut Effect, i: i32) -> f32 {
    unsafe { addon(e) }.values.get(i as usize).copied().unwrap_or(0.)
}

extern "C" fn process(e: *mut Effect, from: *const *const f32, to: *const *mut f32, count: i32) {
    let Ok(count) = usize::try_from(count) else { return };
    // One and the same memory is allowed for both, so these are read and written one by one.
    let (from, to) = unsafe { (*from, *to) };
    let a = unsafe { addon(e) };
    let work = || {
        let Some(r) = &mut a.run else { return false };
        for i in 0..count {
            unsafe { *to.add(i) = r.one(*from.add(i)) };
        }
        true
    };
    if !catch_unwind(AssertUnwindSafe(work)).unwrap_or(false) {
        // The plain voice is better than none.
        a.run = None;
        unsafe { ptr::copy(from, to, count) };
    }
}

extern "C" fn process_double(_: *mut Effect, _: *const *const f64, _: *const *mut f64, _: i32) {}

/// # Safety
/// Called by the program that loads this, which closes what it gets.
#[unsafe(no_mangle)]
pub extern "C" fn VSTPluginMain(_host: *const c_void) -> *mut Effect {
    let v = VoiceSettings::default();
    let mut values = [0.; COUNT];
    values[1..4].copy_from_slice(&[v.pitch as f32, v.level as f32, v.denoise as u8 as f32]);
    Box::into_raw(Box::new(Effect {
        magic: MAGIC,
        dispatcher,
        process,
        set_parameter,
        get_parameter,
        programs: 1,
        parameters: COUNT as i32,
        // Equalizer APO makes one of these for each channel.
        inputs: 1,
        outputs: 1,
        flags: REPLACES,
        reserved: [0; 2],
        delay: BLOCK as i32,
        old: [0; 2],
        ratio: 1.,
        object: Box::into_raw(Box::new(Addon { rate: RATE, values, run: None })),
        user: ptr::null_mut(),
        id: i32::from_be_bytes(*b"OpHV"),
        version: 1,
        process_replacing: process,
        process_double,
        future: [0; 56],
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Does what Equalizer APO does, in the same order.
    struct Host(*mut Effect);

    impl Host {
        fn new(rate: f32, values: &[(&str, f32)]) -> Host {
            let h = Host(VSTPluginMain(ptr::null()));
            let e = unsafe { &*h.0 };
            assert_eq!((e.magic, e.inputs, e.outputs), (0x5673_7450, 1, 1));
            h.call(0, 0, 0, ptr::null_mut(), 0.);
            h.call(SAMPLE_RATE, 0, 0, ptr::null_mut(), rate);
            h.call(11, 0, 480, ptr::null_mut(), 0.);
            for i in 0..e.parameters {
                let mut name = [0u8; 256];
                h.call(PARAMETER_NAME, i, 0, name.as_mut_ptr().cast(), 0.);
                let name = std::ffi::CStr::from_bytes_until_nul(&name).unwrap().to_str().unwrap();
                if let Some((_, v)) = values.iter().find(|(n, _)| *n == name) {
                    (e.set_parameter)(h.0, i, *v);
                    assert_eq!((e.get_parameter)(h.0, i), *v);
                }
            }
            h.call(ON_OFF, 0, 1, ptr::null_mut(), 0.);
            h.call(71, 0, 0, ptr::null_mut(), 0.);
            h
        }
        fn call(&self, code: i32, i: i32, v: isize, p: *mut c_void, f: f32) -> isize {
            unsafe { ((*self.0).dispatcher)(self.0, code, i, v, p, f) }
        }
        fn play(&self, x: &mut [f32]) {
            let p = x.as_mut_ptr();
            unsafe { ((*self.0).process_replacing)(self.0, &p.cast_const(), &p, x.len() as i32) };
        }
    }

    impl Drop for Host {
        fn drop(&mut self) {
            self.call(72, 0, 0, ptr::null_mut(), 0.);
            self.call(ON_OFF, 0, 0, ptr::null_mut(), 0.);
            self.call(CLOSE, 0, 0, ptr::null_mut(), 0.);
        }
    }

    fn sine(rate: f32, seconds: f32, f: f32) -> Vec<f32> {
        (0..(rate * seconds) as usize).map(|i| 0.4 * (std::f32::consts::TAU * f * i as f32 / rate).sin()).collect()
    }

    const PLAIN: [(&str, f32); 4] = [("Preset", 0.), ("Pitch", 0.), ("Level", 100.), ("Denoise", 0.)];

    #[test]
    fn layout_is_the_one_equalizer_apo_expects() {
        use std::mem::{offset_of, size_of};
        assert_eq!(offset_of!(Effect, dispatcher), 8);
        assert_eq!(offset_of!(Effect, programs), 40);
        assert_eq!(offset_of!(Effect, flags), 56);
        assert_eq!(offset_of!(Effect, object), 96);
        assert_eq!(offset_of!(Effect, user), 104);
        assert_eq!(offset_of!(Effect, process_replacing), 120);
        assert_eq!(size_of::<Effect>(), 192);
    }

    #[test]
    fn a_plain_voice_comes_out_unchanged_ten_milliseconds_later() {
        // However Windows cuts the sound into pieces.
        for piece in [480, 441, 128, 1056, 1] {
            let x = sine(48000., 0.5, 300.);
            let mut y = x.clone();
            let h = Host::new(48000., &PLAIN);
            y.chunks_mut(piece).for_each(|c| h.play(c));
            // Each of the two converters adds one sample.
            assert!(y[..482].iter().all(|&v| v == 0.));
            for (i, v) in y[482..].iter().enumerate() {
                assert!((v - x[i]).abs() < 1e-5, "{piece}: {i}");
            }
        }
    }

    #[test]
    fn no_gaps_at_other_rates() {
        for rate in [8000., 16000., 32000., 44100., 96000., 192000.] {
            let mut y = sine(rate, 1., 200.);
            let h = Host::new(rate, &PLAIN);
            y.chunks_mut((rate / 100.) as usize).for_each(|c| h.play(c));
            // A gap would be a jump between two samples.
            let jump = y[(rate / 20.) as usize..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
            assert!(jump < 1.3 * 0.4 * std::f32::consts::TAU * 200. / rate, "{rate}: {jump}");
            let loud = y[(rate / 2.) as usize..].iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!((0.37..0.41).contains(&loud), "{rate}: {loud}");
            let wanted = (BLOCK as f32 * rate / 48000.) as usize;
            let left = unsafe { addon(h.0) }.run.as_ref().unwrap().out.len();
            assert!(left <= 2 * wanted + 16, "{rate}: {left} piled up");
        }
    }

    #[test]
    fn settings_reach_the_voice() {
        let mut y = sine(48000., 1., 300.);
        let h = Host::new(48000., &[("Preset", 0.), ("Pitch", 12.), ("Level", 100.), ("Denoise", 0.)]);
        y.chunks_mut(480).for_each(|c| h.play(c));
        let ups = y[9600..].windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
        assert!((440..520).contains(&ups), "{ups} instead of about 480");
        let with = |v: [f32; 4]| {
            let mut all = [0.; COUNT];
            all[..4].copy_from_slice(&v);
            all[4] = 400.;
            params(&all)
        };
        let p = with([f32::NAN, 99., -5., 0.7]);
        assert_eq!(p.parts, [100, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!((p.preset, p.pitch, p.level, p.denoise), (VoicePreset::ALL[0], 12, 0, true));
        assert_eq!(with([200., 0., 0., 0.]).preset, VoicePreset::Normal);
    }

    #[test]
    fn the_soundboard_is_heard_only_where_it_is_wanted() {
        let app = Ring::create(&board_file()).unwrap();
        let board = Host::new(48000., &[PLAIN.as_slice(), &[("Board", 1.)]].concat());
        let none = Host::new(48000., &PLAIN);
        app.write(&vec![0.3; 4800]);
        let (mut a, mut b) = (vec![0.; 9600], vec![0.; 9600]);
        a.chunks_mut(480).for_each(|c| board.play(c));
        b.chunks_mut(480).for_each(|c| none.play(c));
        assert_eq!(a.iter().filter(|v| (**v - 0.3).abs() < 1e-4).count(), 4800);
        assert!(b.iter().all(|&v| v == 0.));
    }

    #[test]
    fn off_means_the_voice_passes() {
        let x = sine(48000., 0.1, 300.);
        let mut y = x.clone();
        let h = Host::new(48000., &PLAIN);
        h.call(ON_OFF, 0, 0, ptr::null_mut(), 0.);
        h.play(&mut y);
        assert_eq!(x, y);
    }
}
