//! Stereo playback processor for Equalizer APO. No microphone, network or file access.
//! The audio callback is allocation-free and supports in-place processing.
use std::{ffi::c_void, ptr};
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

struct Addon {
    settings: [f32; 2],
    rate: f32,
    delay: [[f32; 2]; 512],
    pos: usize,
    shadow: [f32; 2],
    env: f32,
}
impl Default for Addon {
    fn default() -> Self {
        Self {
            settings: [0.; 2],
            rate: 48000.,
            delay: [[0.; 2]; 512],
            pos: 0,
            shadow: [0.; 2],
            env: 0.,
        }
    }
}
impl Addon {
    fn block(
        &mut self,
        mut read: impl FnMut(usize) -> [f32; 2],
        mut write: impl FnMut(usize, [f32; 2]),
        len: usize,
    ) {
        let space = self.settings[0];
        let strength = self.settings[1];
        let lag = (self.rate * (0.00022 + space * 0.00030)).round() as usize;
        let room = (self.rate * 0.0024).round() as usize;
        let lp = 1. - (-std::f32::consts::TAU * 1750. / self.rate).exp();
        let attack = 1. - (-1. / (0.005 * self.rate)).exp();
        let release = 1. - (-1. / (0.125 * self.rate)).exp();
        for i in 0..len {
            let mut pair = read(i).map(|x| if x.is_finite() { x } else { 0. });
            if space > 0. {
                self.delay[self.pos] = pair;
                let delayed = self.delay[(512 + self.pos - lag) % 512];
                let reflected = self.delay[(512 + self.pos - room) % 512];
                self.pos = (self.pos + 1) % 512;
                for k in 0..2 {
                    self.shadow[k] += lp * (delayed[1 - k] - self.shadow[k]);
                    pair[k] = (pair[k] + space * (0.34 * self.shadow[k] - 0.095 * reflected[k]))
                        / (1. + 0.34 * space);
                }
            }
            if strength > 0. {
                let peak = pair[0].abs().max(pair[1].abs());
                self.env += (peak - self.env) * if peak > self.env { attack } else { release };
                // Linked stereo envelope. Lift quiet details and reduce loud peaks.
                let gain = (0.126 / self.env.max(0.01))
                    .powf(0.66 * strength)
                    .min(1. + strength);
                pair = pair.map(|x| x * gain);
            }
            write(i, pair.map(|x| x.clamp(-1., 1.)));
        }
    }
}
extern "C" fn dispatcher(
    e: *mut Effect,
    code: i32,
    index: i32,
    _: isize,
    to: *mut c_void,
    n: f32,
) -> isize {
    let text = match code {
        CLOSE => {
            unsafe {
                drop(Box::from_raw((*e).object));
                drop(Box::from_raw(e));
            }
            return 1;
        }
        PARAMETER_NAME => {
            if index == 0 {
                "Space"
            } else {
                "Range"
            }
        }
        SAMPLE_RATE => {
            if (8000.0..=192000.0).contains(&n) {
                unsafe {
                    (*(*e).object).rate = n;
                }
            }
            return 1;
        }
        ON_OFF => return 1,
        EFFECT_NAME | PRODUCT => "Perimate Playback",
        VENDOR => "Perimate",
        INTERFACE_VERSION => return 2400,
        _ => return 0,
    };
    if to.is_null() {
        return 0;
    }
    unsafe {
        ptr::copy_nonoverlapping(text.as_ptr(), to.cast(), text.len());
        *to.cast::<u8>().add(text.len()) = 0;
    }
    1
}
extern "C" fn set_parameter(e: *mut Effect, i: i32, v: f32) {
    if (0..2).contains(&i) && v.is_finite() {
        unsafe {
            (*(*e).object).settings[i as usize] = v.clamp(0., 1.);
        }
    }
}
extern "C" fn get_parameter(e: *mut Effect, i: i32) -> f32 {
    if (0..2).contains(&i) {
        unsafe { (*(*e).object).settings[i as usize] }
    } else {
        0.
    }
}
extern "C" fn process(e: *mut Effect, from: *const *const f32, to: *const *mut f32, count: i32) {
    if count <= 0 {
        return;
    }
    unsafe {
        let [l, r] = [*from, *from.add(1)];
        let [a, b] = [*to, *to.add(1)];
        (*(*e).object).block(
            |i| [*l.add(i), *r.add(i)],
            |i, x| {
                *a.add(i) = x[0];
                *b.add(i) = x[1]
            },
            count as usize,
        );
    }
}
extern "C" fn process_double(_: *mut Effect, _: *const *const f64, _: *const *mut f64, _: i32) {}
#[unsafe(no_mangle)]
pub extern "C" fn VSTPluginMain(_: *const c_void) -> *mut Effect {
    Box::into_raw(Box::new(Effect {
        magic: MAGIC,
        dispatcher,
        process,
        set_parameter,
        get_parameter,
        programs: 1,
        parameters: 2,
        inputs: 2,
        outputs: 2,
        flags: REPLACES,
        reserved: [0; 2],
        delay: 0,
        old: [0; 2],
        ratio: 1.,
        object: Box::into_raw(Box::new(Addon::default())),
        user: ptr::null_mut(),
        id: i32::from_be_bytes(*b"PmH9"),
        version: 1,
        process_replacing: process,
        process_double,
        future: [0; 56],
    }))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo() {
        for rate in [8000., 44100., 48000., 96000., 192000.] {
            let mut a = Addon {
                rate,
                ..Default::default()
            };
            a.block(|_| [0.1, -0.2], |_, p| assert_eq!(p, [0.1, -0.2]), 42);
            a.settings[0] = 1.;
            let mut other = false;
            a.block(
                |i| if i == 0 { [1., 0.] } else { [0.; 2] },
                |i, p| {
                    if p[1] != 0. {
                        assert!(i > 0);
                        other = true
                    }
                },
                512,
            );
            assert!(other);
        }
    }
    #[test]
    fn compression() {
        let mut a = Addon::default();
        a.settings[1] = 1.;
        a.block(|_| [0.01, 0.], |_, p| assert!(p[0] > 0.01), 1000);
        a.block(
            |_| [0.8, 0.4],
            |i, p| {
                if i > 1500 {
                    assert!(p[0] < 0.8 && p[1] * 2. == p[0])
                }
            },
            4096,
        );
    }
}
