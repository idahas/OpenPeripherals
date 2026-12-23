//! Which output a program plays on, whatever Windows uses for the others. Windows keeps the choice
//! itself, by the program's file, and falls back to the usual output while the chosen one is gone.
use crate::{sound, win};
use std::ffi::c_void;
use windows::{
    Win32::{
        Media::Audio::{EDataFlow, ERole, eConsole, eMultimedia, eRender},
        System::WinRT::RoGetActivationFactory,
    },
    core::{HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Result, interface},
};

/// Windows' own sound settings use this for the same purpose. Microsoft does not document it. The
/// methods before the last three are not used here, and only hold their places.
macro_rules! policy {
    ($name:ident, $id:literal) => {
        #[interface($id)]
        unsafe trait $name: IUnknown {
            fn p0(&self) -> HRESULT;
            fn p1(&self) -> HRESULT;
            fn p2(&self) -> HRESULT;
            fn p3(&self) -> HRESULT;
            fn p4(&self) -> HRESULT;
            fn p5(&self) -> HRESULT;
            fn p6(&self) -> HRESULT;
            fn p7(&self) -> HRESULT;
            fn p8(&self) -> HRESULT;
            fn p9(&self) -> HRESULT;
            fn p10(&self) -> HRESULT;
            fn p11(&self) -> HRESULT;
            fn p12(&self) -> HRESULT;
            fn p13(&self) -> HRESULT;
            fn p14(&self) -> HRESULT;
            fn p15(&self) -> HRESULT;
            fn p16(&self) -> HRESULT;
            fn p17(&self) -> HRESULT;
            fn p18(&self) -> HRESULT;
            fn p19(&self) -> HRESULT;
            fn p20(&self) -> HRESULT;
            fn p21(&self) -> HRESULT;
            fn set_output(&self, process: u32, flow: EDataFlow, role: ERole, device: *mut c_void) -> HRESULT;
            fn get_output(&self, process: u32, flow: EDataFlow, role: ERole, device: *mut *mut c_void) -> HRESULT;
        }
    };
}
policy!(IPolicy, "ab3d4648-e242-459f-b02f-541c70306324");
// Before Windows 10 21H2. The same methods.
policy!(IPolicyBefore, "2a59116d-6c4f-45e0-a74f-707e3fef9258");

enum Policy {
    Now(IPolicy),
    Before(IPolicyBefore),
}

const BEFORE: &str = r"\\?\SWD#MMDEVAPI#";
const AFTER: &str = "#{e6327cad-dcec-4949-ae8a-991e976a79d2}";

fn long(id: &str) -> String {
    format!("{BEFORE}{id}{AFTER}")
}

fn short(long: &str) -> Option<String> {
    let id = long.strip_prefix(BEFORE)?;
    Some(id.split('#').next().unwrap_or(id).to_lowercase()).filter(|i| !i.is_empty())
}

impl Policy {
    fn new() -> Result<Policy> {
        let name = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        unsafe {
            RoGetActivationFactory::<IPolicy>(&name).map(Policy::Now).or_else(|_| RoGetActivationFactory::<IPolicyBefore>(&name).map(Policy::Before))
        }
    }

    fn get(&self, process: u32) -> Result<Option<String>> {
        let mut id = HSTRING::new();
        let to = (&raw mut id).cast();
        unsafe {
            match self {
                Policy::Now(p) => p.get_output(process, eRender, eMultimedia, to),
                Policy::Before(p) => p.get_output(process, eRender, eMultimedia, to),
            }
            .ok()?;
        }
        Ok(short(&id.to_string()))
    }

    fn set(&self, process: u32, output: Option<&str>) -> Result<()> {
        // An empty text is no text at all to Windows, which means the usual output.
        let id = HSTRING::from(output.map(long).unwrap_or_default());
        for role in [eConsole, eMultimedia] {
            unsafe {
                let raw = std::mem::transmute_copy::<HSTRING, *mut c_void>(&id);
                match self {
                    Policy::Now(p) => p.set_output(process, eRender, role, raw),
                    Policy::Before(p) => p.set_output(process, eRender, role, raw),
                }
                .ok()?;
            }
        }
        Ok(())
    }
}

/// The outputs chosen for these programs. Those that follow Windows have none.
pub fn read(all: &[String]) -> Result<Vec<Option<String>>> {
    let _com = sound::Com::new();
    let policy = Policy::new()?;
    let names = win::programs();
    Ok(all.iter().map(|exe| names.iter().filter(|(_, n)| *n == exe).find_map(|(id, _)| policy.get(*id).ok().flatten())).collect())
}

/// Let a program play on one output, or on the usual one again.
pub fn set(exe: &str, output: Option<&str>) -> std::result::Result<(), String> {
    let _com = sound::Com::new();
    let policy = Policy::new().map_err(|_| "This version of Windows cannot do that.")?;
    let mut result = Err(format!("{} is not running.", crate::mixer::name(exe)));
    for (id, _) in win::programs().iter().filter(|(_, n)| *n == exe) {
        match policy.set(*id, output) {
            Ok(()) => result = Ok(()),
            // Of a program's many processes some are closed to others.
            Err(e) if result.is_err() => result = Err(format!("Windows did not move it: {e}")),
            Err(_) => {}
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names_go_there_and_back() {
        let id = "{0.0.0.00000000}.{b1234567-0000-0000-0000-000000000002}";
        assert_eq!(short(&long(id)).as_deref(), Some(id));
        assert_eq!(short(""), None);
    }

    /// Only for this test's own process, and undone at the end.
    #[test]
    #[ignore = "asks Windows"]
    fn windows_keeps_the_output_of_a_program() {
        let now = sound::read().unwrap();
        let _com = sound::Com::new();
        let (p, me) = (Policy::new().unwrap(), std::process::id());
        assert_eq!(p.get(me).unwrap(), None);
        for d in &now.outputs {
            p.set(me, Some(&d.id)).unwrap();
            assert_eq!(p.get(me).unwrap(), Some(d.id.to_lowercase()), "{}", d.label());
        }
        p.set(me, None).unwrap();
        assert_eq!(p.get(me).unwrap(), None);
    }
}
