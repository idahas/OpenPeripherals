//! The way of the soundboard into the microphone: a file that the app and the voice add-on inside
//! Windows' audio service both have in memory. The app writes, the add-on only reads.
//! Mono, 48 kHz.
use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io,
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    ptr::null,
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};

/// A power of two, a little over a second.
const LEN: usize = 1 << 16;
const HEAD: usize = 64;
const SIZE: usize = HEAD + LEN * 4;
const MAGIC: u64 = u64::from_le_bytes(*b"OPBoard1");
/// The app writes this far ahead.
pub const LEAD: u64 = 5760;
/// More than this waiting means the clocks drifted apart.
const MOST: u64 = 19200;
/// Who starts to listen in the middle of a sound first lets this much gather, or every small delay
/// of the app would be heard as a gap.
const RESERVE: u64 = LEAD / 2;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileMappingW(file: *mut c_void, security: *const c_void, protect: u32, high: u32, low: u32, name: *const u16) -> *mut c_void;
    fn MapViewOfFile(mapping: *mut c_void, access: u32, high: u32, low: u32, size: usize) -> *mut c_void;
    fn UnmapViewOfFile(at: *const c_void) -> i32;
    fn CloseHandle(h: *mut c_void) -> i32;
}

/// Where every user's programs may write and the audio service may read.
pub fn path() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| "C:\\ProgramData".into())).join("OpenPeripherals\\soundboard.bin")
}

pub struct Ring(*mut u8);

// SAFETY: only read and written through atomics.
unsafe impl Send for Ring {}

impl Drop for Ring {
    fn drop(&mut self) {
        unsafe { UnmapViewOfFile(self.0.cast()) };
    }
}

impl Ring {
    fn map(f: &File, write: bool) -> Option<Ring> {
        // Windows does not let anyone shorten a file while it is in memory like this.
        let (protect, access) = if write { (4, 2) } else { (2, 4) };
        unsafe {
            let m = CreateFileMappingW(f.as_raw_handle().cast(), null(), protect, 0, SIZE as u32, null());
            if m.is_null() {
                return None;
            }
            let at = MapViewOfFile(m, access, 0, 0, SIZE);
            CloseHandle(m);
            (!at.is_null()).then_some(Ring(at.cast()))
        }
    }

    pub fn create(path: &Path) -> io::Result<Ring> {
        std::fs::create_dir_all(path.parent().ok_or(io::ErrorKind::NotFound)?)?;
        let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
        if f.metadata()?.len() != SIZE as u64 {
            f.set_len(SIZE as u64)?;
        }
        let r = Ring::map(&f, true).ok_or_else(io::Error::last_os_error)?;
        r.number(0).store(MAGIC, Ordering::Release);
        Ok(r)
    }

    pub fn open(path: &Path) -> Option<Ring> {
        let f = File::open(path).ok()?;
        let m = f.metadata().ok()?;
        if !m.is_file() || m.len() != SIZE as u64 {
            return None;
        }
        Ring::map(&f, false).filter(|r| r.number(0).load(Ordering::Acquire) == MAGIC)
    }

    fn number(&self, i: usize) -> &AtomicU64 {
        unsafe { &*self.0.cast::<AtomicU64>().add(i) }
    }

    fn sample(&self, at: u64) -> &AtomicU32 {
        unsafe { &*self.0.add(HEAD).cast::<AtomicU32>().add(at as usize % LEN) }
    }

    fn written(&self) -> u64 {
        self.number(1).load(Ordering::Acquire)
    }

    pub fn write(&self, x: &[f32]) {
        let at = self.written();
        for (i, v) in x.iter().enumerate() {
            self.sample(at.wrapping_add(i as u64)).store(v.to_bits(), Ordering::Relaxed);
        }
        self.number(1).store(at.wrapping_add(x.len() as u64), Ordering::Release);
    }
}

/// One listener. Every microphone channel has its own place in the sound.
pub struct Reader {
    ring: Ring,
    at: u64,
    /// Nothing in reserve, and what was written when it was last looked at.
    empty: bool,
    seen: u64,
}

impl Reader {
    pub fn new(ring: Ring) -> Reader {
        let at = ring.written();
        Reader { ring, at, empty: true, seen: at }
    }

    /// Add what the app plays. Nothing happens while it plays nothing.
    pub fn mix(&mut self, block: &mut [f32]) {
        let end = self.ring.written();
        let waiting = end.wrapping_sub(self.at);
        if waiting == 0 {
            self.empty = true;
            self.seen = end;
            return;
        }
        // The end of a sound is short and grows no more: then it is played as it is.
        if self.empty && waiting < RESERVE && end != self.seen {
            self.seen = end;
            return;
        }
        self.empty = false;
        // Too far behind, or the file was started again.
        if waiting > MOST {
            self.at = end.wrapping_sub(LEAD.min(end));
        }
        for x in block.iter_mut() {
            if self.at == end {
                self.empty = true;
                return;
            }
            let v = f32::from_bits(self.ring.sample(self.at).load(Ordering::Relaxed));
            // Any program could have written this.
            if v.is_finite() {
                *x += v.clamp(-1., 1.);
            }
            self.at = self.at.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("op-ring-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("x").join("board.bin")
    }

    #[test]
    fn every_reader_hears_everything_once() {
        let f = file("once");
        assert!(Ring::open(&f).is_none());
        let w = Ring::create(&f).unwrap();
        let mut readers = [Reader::new(Ring::open(&f).unwrap()), Reader::new(Ring::open(&f).unwrap())];
        let x: Vec<f32> = (0..1000).map(|i| i as f32 / 2000.).collect();
        w.write(&x);
        for r in &mut readers {
            let mut y = vec![0.25; 1200];
            // Short as it is, it is played one block later.
            r.mix(&mut [0.; 480]);
            y.chunks_mut(480).for_each(|c| r.mix(c));
            assert!(y[..1000].iter().zip(&x).all(|(y, x)| (y - x - 0.25).abs() < 1e-6));
            assert!(y[1000..].iter().all(|&v| v == 0.25));
        }
        // Who starts to listen later does not hear what is over.
        let mut late = [0.; 480];
        Reader::new(Ring::open(&f).unwrap()).mix(&mut late);
        assert_eq!(late, [0.; 480]);
    }

    /// A chat app that opens the microphone anew in the middle of a sound.
    #[test]
    fn a_reserve_gathers_first() {
        let f = file("reserve");
        let w = Ring::create(&f).unwrap();
        w.write(&vec![0.5; LEAD as usize]);
        let mut r = Reader::new(Ring::open(&f).unwrap());
        let mut heard = vec![];
        for i in 0..100 {
            // The app is late every now and then, and makes up for it.
            if i % 4 != 0 {
                w.write(&vec![0.5; if i % 4 == 1 { 960 } else { 480 }]);
            }
            let mut b = [0.; 480];
            r.mix(&mut b);
            heard.extend(b);
        }
        let first = heard.iter().position(|v| *v > 0.).unwrap();
        assert!(first <= LEAD as usize, "{first}");
        assert!(heard[first..].iter().all(|v| *v == 0.5), "no gap");
    }

    #[test]
    fn a_late_reader_catches_up_and_bad_samples_are_left_out() {
        let f = file("late");
        let w = Ring::create(&f).unwrap();
        let mut r = Reader::new(Ring::open(&f).unwrap());
        w.write(&vec![0.5; 40000]);
        w.write(&[f32::NAN, 9.]);
        let mut y = vec![0.; 8000];
        r.mix(&mut y);
        assert_eq!(y.iter().filter(|v| **v != 0.).count(), LEAD as usize - 1);
        assert!(y.iter().all(|v| (0. ..=1.).contains(v)));
        // Something else in its place is not opened.
        drop((w, r));
        std::fs::write(&f, "short").unwrap();
        assert!(Ring::open(&f).is_none());
    }
}
