//! Windows USVFS adapter and virtual Data mapping builder.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use mo2_core::{plan_origins, FileTree, Instance, OriginKind, ProfileSnapshot, TreeOptions};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub directory: bool,
    pub create_target: bool,
}

/// Map enabled origin directories in ascending priority order. USVFS merges
/// these layers at the Data target, and overwrite's create-target makes files
/// created by tools land in the instance's overwrite directory.
pub fn build_data_mappings(tree: &FileTree, instance: &Instance) -> Result<Vec<Mapping>> {
    let data = instance
        .game_data_dir()?
        .context("game Data directory is not configured in ModOrganizer.ini")?;
    let mods_dir = instance.mods_dir();
    let overwrite_dir = instance.overwrite_dir();
    let mut mappings = Vec::new();

    for origin in &tree.origins {
        if origin.kind != OriginKind::Overwrite && origin.kind != OriginKind::Mod {
            continue;
        }
        let root = match origin.kind {
            OriginKind::Data => continue,
            OriginKind::Mod => mods_dir.join(&origin.name),
            OriginKind::Overwrite => overwrite_dir.clone(),
        };
        let source = if root.join("Data").is_dir() {
            root.join("Data")
        } else {
            root
        };
        if source.is_dir() {
            mappings.push(Mapping {
                source,
                destination: data.clone(),
                directory: true,
                create_target: origin.kind == OriginKind::Overwrite,
            });
        }
    }
    Ok(mappings)
}

pub fn build_profile_mappings(root: &Path, profile: &str) -> Result<Vec<Mapping>> {
    let instance = Instance::open(root.to_path_buf())?;
    let snapshot = ProfileSnapshot::load(instance.profile(profile)?)?;
    let specs = plan_origins(&instance, &snapshot, &TreeOptions::with_data())?;
    let tree = FileTree::build(&specs, |_| true)?.context("overlay tree build cancelled")?;
    build_data_mappings(&tree, &instance)
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        ffi::{c_char, c_void, CString, OsStr},
        os::windows::ffi::OsStrExt,
        ptr::null_mut,
    };
    use windows_sys::Win32::Foundation::{CloseHandle, FreeLibrary, BOOL, HANDLE, HMODULE};
    use windows_sys::Win32::System::{
        LibraryLoader::{GetProcAddress, LoadLibraryW},
        Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE, STARTUPINFOW},
    };

    type Params = *mut c_void;
    type SetName = unsafe extern "system" fn(Params, *const c_char);
    type CreateParams = unsafe extern "system" fn() -> Params;
    type FreeParams = unsafe extern "system" fn(Params);
    type SetBool = unsafe extern "system" fn(Params, BOOL);
    type SetLogLevel = unsafe extern "system" fn(Params, u8);
    type SetDumpType = unsafe extern "system" fn(Params, u8);
    type SetPath = unsafe extern "system" fn(Params, *const c_char);
    type SetDelay = unsafe extern "system" fn(Params, i32);
    type InitLogging = unsafe extern "system" fn(BOOL);
    type CreateVfs = unsafe extern "system" fn(Params) -> BOOL;
    type LinkFile = unsafe extern "system" fn(*const u16, *const u16, u32) -> BOOL;
    type LinkDirectory = unsafe extern "system" fn(*const u16, *const u16, u32) -> BOOL;
    type Spawn = unsafe extern "system" fn(
        *const u16,
        *mut u16,
        *mut c_void,
        *mut c_void,
        BOOL,
        u32,
        *mut c_void,
        *const u16,
        *mut STARTUPINFOW,
        *mut ProcessInfo,
    ) -> BOOL;

    #[repr(C)]
    struct ProcessInfo {
        process: HANDLE,
        thread: HANDLE,
        process_id: u32,
        thread_id: u32,
    }

    struct Dll(HMODULE);
    impl Drop for Dll {
        fn drop(&mut self) {
            unsafe {
                FreeLibrary(self.0);
            }
        }
    }

    unsafe fn symbol<T: Copy>(dll: &Dll, name: &'static [u8]) -> Result<T> {
        let proc = GetProcAddress(dll.0, name.as_ptr());
        let Some(proc) = proc else {
            anyhow::bail!(
                "USVFS export not found: {}",
                String::from_utf8_lossy(&name[..name.len() - 1])
            );
        };
        Ok(std::mem::transmute_copy(&proc))
    }

    fn wide(value: &OsStr) -> Vec<u16> {
        value.encode_wide().chain(Some(0)).collect()
    }

    /// Launch through an already configured VFS; caller can run this on a worker thread.
    pub fn launch(
        dll_path: &Path,
        instance_name: &str,
        mappings: &[Mapping],
        exe: &Path,
        args: &str,
        cwd: &Path,
    ) -> Result<u32> {
        unsafe {
            let dll = Dll(LoadLibraryW(wide(dll_path.as_os_str()).as_ptr()));
            if dll.0.is_null() {
                anyhow::bail!("could not load USVFS DLL: {}", dll_path.display());
            }
            let create_params: CreateParams = symbol(&dll, b"usvfsCreateParameters\0")?;
            let free_params: FreeParams = symbol(&dll, b"usvfsFreeParameters\0")?;
            let set_name: SetName = symbol(&dll, b"usvfsSetInstanceName\0")?;
            let set_debug: SetBool = symbol(&dll, b"usvfsSetDebugMode\0")?;
            let set_log: SetLogLevel = symbol(&dll, b"usvfsSetLogLevel\0")?;
            let set_dump: SetDumpType = symbol(&dll, b"usvfsSetCrashDumpType\0")?;
            let set_dump_path: SetPath = symbol(&dll, b"usvfsSetCrashDumpPath\0")?;
            let set_delay: SetDelay = symbol(&dll, b"usvfsSetProcessDelay\0")?;
            let init_logging: InitLogging = symbol(&dll, b"usvfsInitLogging\0")?;
            let create_vfs: CreateVfs = symbol(&dll, b"usvfsCreateVFS\0")?;
            let link_file: LinkFile = symbol(&dll, b"usvfsVirtualLinkFile\0")?;
            let link_dir: LinkDirectory = symbol(&dll, b"usvfsVirtualLinkDirectoryStatic\0")?;
            let spawn: Spawn = symbol(&dll, b"usvfsCreateProcessHooked\0")?;
            let clear: unsafe extern "system" fn() = symbol(&dll, b"usvfsClearVirtualMappings\0")?;
            let disconnect: unsafe extern "system" fn() = symbol(&dll, b"usvfsDisconnectVFS\0")?;

            let params = create_params();
            if params.is_null() {
                anyhow::bail!("usvfsCreateParameters failed");
            }
            let name = CString::new(instance_name)?;
            let dump_path = CString::new(".")?;
            set_name(params, name.as_ptr());
            set_debug(params, 0);
            set_log(params, 1);
            set_dump(params, 0);
            set_dump_path(params, dump_path.as_ptr());
            set_delay(params, 0);
            init_logging(0);
            let created = create_vfs(params);
            free_params(params);
            if created == 0 {
                anyhow::bail!("usvfsCreateVFS failed");
            }

            clear();
            for mapping in mappings {
                let src = wide(mapping.source.as_os_str());
                let dst = wide(mapping.destination.as_os_str());
                let linked = if mapping.directory {
                    let flags = 0x8 | if mapping.create_target { 0x4 } else { 0 };
                    link_dir(src.as_ptr(), dst.as_ptr(), flags)
                } else {
                    link_file(src.as_ptr(), dst.as_ptr(), 0)
                };
                if linked == 0 {
                    disconnect();
                    anyhow::bail!(
                        "USVFS mapping failed: {} -> {}",
                        mapping.source.display(),
                        mapping.destination.display()
                    );
                }
            }

            let app: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
            let command_exe = exe.display().to_string();
            let cmdline = if args.trim().is_empty() {
                format!("\"{}\"", command_exe)
            } else {
                format!("\"{}\" {}", command_exe, args)
            };
            let mut cmd: Vec<u16> = cmdline.encode_utf16().chain(Some(0)).collect();
            let work = wide(cwd.as_os_str());
            let mut startup: STARTUPINFOW = std::mem::zeroed();
            startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
            let mut pi = ProcessInfo {
                process: null_mut(),
                thread: null_mut(),
                process_id: 0,
                thread_id: 0,
            };
            if spawn(
                app.as_ptr(),
                cmd.as_mut_ptr(),
                null_mut(),
                null_mut(),
                0,
                0x0100_0000,
                null_mut(),
                work.as_ptr(),
                &mut startup,
                &mut pi,
            ) == 0
            {
                disconnect();
                anyhow::bail!("usvfsCreateProcessHooked failed");
            }
            WaitForSingleObject(pi.process, INFINITE);
            let mut exit_code = 0;
            let ok = GetExitCodeProcess(pi.process, &mut exit_code);
            CloseHandle(pi.thread);
            CloseHandle(pi.process);
            disconnect();
            if ok == 0 {
                anyhow::bail!("GetExitCodeProcess failed");
            }
            Ok(exit_code)
        }
    }
}

#[cfg(windows)]
pub use platform::launch;

#[cfg(not(windows))]
pub fn launch(
    _dll_path: &Path,
    _instance_name: &str,
    _mappings: &[Mapping],
    _exe: &Path,
    _args: &str,
    _cwd: &Path,
) -> Result<u32> {
    anyhow::bail!("USVFS launch is only supported on Windows")
}
