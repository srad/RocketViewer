//! Windows owns default selections. The viewer can only read them and open the
//! dialogs in which the user changes them.
use std::path::Path;

pub trait DefaultApps: Send + Sync {
    /// Whether this is the copy that Setup registered with Windows.
    fn installed(&self) -> bool;
    /// Whether RocketViewer opens this format. None if Windows can't tell.
    fn is_default(&self, extension: &str) -> Option<bool>;
    /// Open the Windows dialog that can set the default app for this file's format.
    /// Windows then opens the file with the chosen app.
    fn choose(&self, file: &Path) -> bool;
    fn open_settings(&self) -> bool;
}

#[cfg(windows)]
pub use native::WindowsDefaults;

#[cfg(windows)]
#[allow(unsafe_code)]
mod native {
    use super::*;
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
    use windows::{
        core::{h, w, HSTRING, PCWSTR, PWSTR},
        Win32::{
            Foundation::ERROR_NO_ASSOCIATION,
            System::{Com::*, Registry::*},
            UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
        },
    };

    #[derive(Debug)]
    pub struct WindowsDefaults;

    // Each operation runs on a private thread. Release COM objects before leaving its STA.
    struct Apartment;
    impl Apartment {
        fn enter() -> Option<Self> {
            // SAFETY: null reserved argument. Each successful initialization is balanced below.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
                .ok()
                .ok()
                .map(|_| Self)
        }
    }
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: the guard stays on the calling thread.
            unsafe { CoUninitialize() };
        }
    }

    fn same_executable(path: PathBuf) -> Option<bool> {
        let current = std::env::current_exe().ok()?.canonicalize().ok()?;
        Some(path.canonicalize().ok()? == current)
    }

    // None means Windows could not identify the current default.
    fn handler(reg: &IApplicationAssociationRegistration, extension: &str) -> Option<bool> {
        let ext = HSTRING::from(format!(".{extension}"));
        // SAFETY: ext lives through the call. The shell returns an owned, terminated COM string.
        let id = match unsafe { reg.QueryCurrentDefault(&ext, AT_FILEEXTENSION, AL_EFFECTIVE) } {
            Ok(id) => id,
            Err(e) if e.code() == ERROR_NO_ASSOCIATION.to_hresult() => return Some(false),
            Err(_) => return None,
        };
        if id.is_null() {
            return None;
        }
        let name = unsafe {
            let value = id.to_string();
            CoTaskMemFree(Some(id.as_ptr().cast()));
            value.ok()?
        };
        if name.eq_ignore_ascii_case("RocketViewer.Image") {
            return Some(true);
        }
        if !name.eq_ignore_ascii_case(r"Applications\rocketviewer.exe") {
            return Some(false);
        }
        let mut buf = vec![0u16; 32768];
        let mut size = buf.len() as u32;
        // SAFETY: size is the number of writable UTF-16 code units, including the terminator.
        unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                ASSOCSTR_EXECUTABLE,
                &ext,
                w!("open"),
                Some(PWSTR(buf.as_mut_ptr())),
                &mut size,
            )
        }
        .ok()
        .ok()?;
        let path = OsString::from_wide(buf.get(..size.checked_sub(1)? as usize)?);
        same_executable(path.into())
    }

    enum Verb {
        Open,
        ChooseApp,
    }

    fn launch(verb: Verb, target: &HSTRING) -> bool {
        // Windows registers its app dialog only for files without a default app. Naming
        // that class opens the dialog for every format.
        let (name, class, class_flag) = match verb {
            Verb::Open => (w!("open"), PCWSTR::null(), 0),
            Verb::ChooseApp => (w!("openas"), w!("Unknown"), SEE_MASK_CLASSNAME),
        };
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            // The calling thread exits right after this, so wait for the launch to complete.
            fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC | class_flag,
            lpVerb: name,
            lpClass: class,
            lpFile: PCWSTR(target.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: all strings are terminated and, like info, valid for this call.
        unsafe { ShellExecuteExW(&mut info) }
            .inspect_err(|e| tracing::warn!(%e, "Windows could not open {target}"))
            .is_ok()
    }

    impl DefaultApps for WindowsDefaults {
        fn installed(&self) -> bool {
            if crate::shell::is_portable() {
                return false;
            }
            let mut buf = vec![0u16; 32768];
            let mut bytes = (buf.len() * 2) as u32;
            // SAFETY: RegGetValueW takes the buffer size in bytes and terminates REG_SZ.
            let result = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    w!("Software\\srad\\RocketViewer"),
                    w!("InstallDir"),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut bytes),
                )
            };
            result.is_ok() && bytes > 2 && {
                let dir = PathBuf::from(OsString::from_wide(&buf[..bytes as usize / 2 - 1]));
                same_executable(dir.join("rocketviewer.exe")) == Some(true)
            }
        }

        fn is_default(&self, extension: &str) -> Option<bool> {
            let _apartment = Apartment::enter()?;
            // SAFETY: initialization succeeded and reg is released before the apartment.
            let reg: IApplicationAssociationRegistration = unsafe {
                CoCreateInstance(
                    &ApplicationAssociationRegistration,
                    None,
                    CLSCTX_INPROC_SERVER,
                )
            }
            .ok()?;
            handler(&reg, extension)
        }

        fn choose(&self, file: &Path) -> bool {
            let Some(_apartment) = Apartment::enter() else {
                return false;
            };
            launch(Verb::ChooseApp, &HSTRING::from(file.as_os_str()))
        }

        fn open_settings(&self) -> bool {
            let Some(_apartment) = Apartment::enter() else {
                return false;
            };
            !crate::shell::is_portable()
                && (launch(
                    Verb::Open,
                    h!("ms-settings:defaultapps?registeredAppUser=RocketViewer"),
                ) || launch(Verb::Open, h!("ms-settings:defaultapps")))
        }
    }

    #[test]
    fn formats_without_a_default_app_are_not_reported_as_errors() {
        // Read-only. Windows has no handler for this made-up extension.
        assert_eq!(
            WindowsDefaults.is_default("rocketviewer-no-such-format"),
            Some(false)
        );
    }
}
