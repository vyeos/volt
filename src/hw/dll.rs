//! A DLL loaded at run time from System32, or from a full path after its
//! NVIDIA signature checks out, so a file of the same name in the working
//! folder is never picked up instead.

use anyhow::{Result, anyhow, bail};

pub struct Library {
    #[cfg(windows)]
    module: windows::Win32::Foundation::HMODULE,
}

// SAFETY: a module handle is valid on any thread until FreeLibrary.
unsafe impl Send for Library {}
unsafe impl Sync for Library {}

impl Library {
    #[cfg(windows)]
    pub fn system(name: &str) -> Result<Library> {
        use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
        use windows::core::HSTRING;

        // SAFETY: a valid, null-terminated name; search limited to System32.
        let module = unsafe { LoadLibraryExW(&HSTRING::from(name), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
            .map_err(|e| anyhow!("Couldn't load {name}: {e}"))?;
        Ok(Library { module })
    }

    #[cfg(not(windows))]
    pub fn system(name: &str) -> Result<Library> {
        bail!("{name} is Windows only")
    }

    /// Loads the DLL at `path`, which must be signed by NVIDIA. What it loads
    /// in turn comes from its own folder or System32, never the working folder.
    #[cfg(windows)]
    pub fn nvidia_at(path: &std::path::Path) -> Result<Library> {
        use windows::Win32::System::LibraryLoader::{
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        };
        use windows::core::HSTRING;

        super::trust::verify(path)?;
        // SAFETY: a valid, null-terminated, absolute path.
        let module = unsafe {
            LoadLibraryExW(
                &HSTRING::from(path.as_os_str()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        }
        .map_err(|e| anyhow!("Couldn't load {}: {e}", path.display()))?;
        Ok(Library { module })
    }

    #[cfg(not(windows))]
    pub fn nvidia_at(path: &std::path::Path) -> Result<Library> {
        bail!("{} is Windows only", path.display())
    }

    /// Points this module's import of the system function `name` at `with`,
    /// for this module only, and says how many imports that was.
    ///
    /// # Safety
    /// `with` must be a function of `name`'s signature that lives as long as
    /// the process, and no other thread may be calling into the module.
    #[cfg(windows)]
    pub unsafe fn replace_import(&self, name: &str, with: *const std::ffi::c_void) -> Result<usize> {
        use windows::Win32::System::Memory::{PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualProtect};

        let base = self.module.0 as *const u8;
        let mut replaced = 0;
        // SAFETY: the loader has checked and mapped the module; the offsets
        // are the 64-bit PE format's. Import directory: entry 1 of the data
        // directories, 112 bytes into the optional header. Its descriptors
        // are 20 bytes: names at 0, the DLL at 12, addresses at 16.
        unsafe {
            let u32_at = |at: usize| base.add(at).cast::<u32>().read_unaligned() as usize;
            let pe = u32_at(0x3c);
            let mut desc = u32_at(pe + 24 + 112 + 8);
            while desc != 0 && u32_at(desc + 12) != 0 {
                let (names, slots) = (u32_at(desc), u32_at(desc + 16));
                desc += 20;
                if names == 0 {
                    continue;
                }
                for i in 0.. {
                    let entry = base.add(names + i * 8).cast::<u64>().read_unaligned();
                    if entry == 0 {
                        break;
                    }
                    // By number, not by name.
                    if entry >> 63 == 1 {
                        continue;
                    }
                    // A two-byte hint, then the name.
                    let found = std::ffi::CStr::from_ptr(base.add(entry as usize + 2).cast());
                    if found.to_bytes() != name.as_bytes() {
                        continue;
                    }
                    let slot = base.add(slots + i * 8).cast_mut().cast::<*const std::ffi::c_void>();
                    let mut old = PAGE_PROTECTION_FLAGS(0);
                    VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old)?;
                    slot.write(with);
                    VirtualProtect(slot.cast(), 8, old, &mut old)?;
                    replaced += 1;
                }
            }
        }
        Ok(replaced)
    }

    /// Looks up a function and casts it to `T`, a function pointer type.
    ///
    /// # Safety
    /// `T` must be the function's real signature.
    #[cfg(windows)]
    pub unsafe fn sym<T: Copy>(&self, name: &str) -> Result<T> {
        use windows::Win32::System::LibraryLoader::GetProcAddress;
        use windows::core::PCSTR;

        assert_eq!(size_of::<T>(), size_of::<usize>());
        let cname = std::ffi::CString::new(name)?;
        // SAFETY: a valid module and a null-terminated name.
        let Some(f) = (unsafe { GetProcAddress(self.module, PCSTR(cname.as_ptr() as *const u8)) }) else {
            bail!("{name} is missing");
        };
        // SAFETY: the caller promises T is the right function pointer type.
        Ok(unsafe { std::mem::transmute_copy(&f) })
    }

    #[cfg(not(windows))]
    pub unsafe fn sym<T: Copy>(&self, name: &str) -> Result<T> {
        bail!("{name} is missing")
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        #[cfg(windows)]
        // SAFETY: paired with the LoadLibraryExW in `system`.
        unsafe {
            let _ = windows::Win32::Foundation::FreeLibrary(self.module);
        }
    }
}
