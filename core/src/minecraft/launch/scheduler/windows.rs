use super::{Cpu, Policy, Role, Scan, Topology};
use std::{
    io,
    mem::{size_of, size_of_val},
    os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle},
    process::Child,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_TIMEOUT},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        },
        LibraryLoader::{GetModuleHandleA, GetProcAddress},
        SystemInformation::{
            CpuSetInformation, GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION,
        },
        Threading::*,
    },
};

pub(super) fn topology() -> Option<Topology> {
    // Group-relative affinity masks cannot describe a multi-group process.
    // Avoid making a budget from a partial view of the machine.
    let mut mask = 0;
    let mut system = 0;
    let mut bytes = 0;
    // SAFETY: the process pseudo-handle is valid for these queries.
    let process = unsafe { GetCurrentProcess() };
    unsafe {
        if GetActiveProcessorGroupCount() != 1
            || GetProcessAffinityMask(process, &mut mask, &mut system) == 0
        {
            return None;
        }
        GetSystemCpuSetInformation(ptr::null_mut(), 0, &mut bytes, process, 0);
    }
    if bytes == 0 {
        return None;
    }
    let mut entries = vec![
        SYSTEM_CPU_SET_INFORMATION::default();
        (bytes as usize).div_ceil(size_of::<SYSTEM_CPU_SET_INFORMATION>())
    ];
    // SAFETY: the aligned buffer holds at least the requested byte count.
    if unsafe { GetSystemCpuSetInformation(entries.as_mut_ptr(), bytes, &mut bytes, process, 0) }
        == 0
        || bytes as usize > size_of_val(&entries[..])
    {
        return None;
    }
    let mut required = 0;
    unsafe { GetProcessDefaultCpuSets(process, ptr::null_mut(), 0, &mut required) };
    let mut selected = vec![0; required as usize];
    if required > 0
        && unsafe {
            GetProcessDefaultCpuSets(process, selected.as_mut_ptr(), required, &mut required)
        } == 0
    {
        return None;
    }
    let mut cpus = Vec::new();
    let mut offset = 0;
    while offset + size_of::<SYSTEM_CPU_SET_INFORMATION>() <= bytes as usize {
        // SAFETY: records may grow on newer systems. Check bounds before reading
        // their known prefix and advance using the record's own Size.
        let record = unsafe { entries.as_ptr().byte_add(offset).read_unaligned() };
        let size = record.Size as usize;
        if size < size_of::<SYSTEM_CPU_SET_INFORMATION>() || size > bytes as usize - offset {
            return None;
        }
        offset += size;
        if record.Type != CpuSetInformation {
            continue;
        }
        let cpu = unsafe { record.Anonymous.CpuSet };
        if mask & 1usize.checked_shl(cpu.LogicalProcessorIndex.into())? == 0
            || (!selected.is_empty() && !selected.contains(&cpu.Id))
        {
            continue;
        }
        // Exclude CPU sets reserved for a different process.
        if unsafe { cpu.Anonymous1.AllFlags } & 0b110 == 0b010 {
            continue;
        }
        cpus.push(Cpu {
            core: cpu.CoreIndex.into(),
            capacity: Some(cpu.EfficiencyClass.into()),
            cache: Some(cpu.LastLevelCacheIndex.into()),
            node: Some(cpu.NumaNodeIndex.into()),
        });
    }
    Topology::from_cpus(&cpus)
}

type Description = unsafe extern "system" fn(HANDLE, *mut *mut u16) -> i32;
pub(super) struct Process {
    handle: OwnedHandle,
    pid: u32,
    description: Description,
}

impl Process {
    pub(super) fn open(child: &Child) -> io::Result<Self> {
        // Resolve at runtime so older Windows builds still launch the game.
        // SAFETY: KernelBase stays loaded and the type matches GetThreadDescription.
        let description = unsafe {
            let module = GetModuleHandleA(c"KernelBase.dll".as_ptr().cast());
            if module.is_null() {
                return Err(io::Error::last_os_error());
            }
            let function = GetProcAddress(module, c"GetThreadDescription".as_ptr().cast())
                .ok_or(io::ErrorKind::Unsupported)?;
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Description>(function)
        };
        Ok(Self {
            handle: child.as_handle().try_clone_to_owned()?,
            pid: child.id(),
            description,
        })
    }

    pub(super) fn scan(&self, policy: &Policy, scan: &mut Scan) -> io::Result<()> {
        // SAFETY: the snapshot is owned for the entire enumeration. Only open
        // threads whose owner matches the game, then verify again by handle.
        unsafe {
            let raw = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if raw == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let snapshot = OwnedHandle::from_raw_handle(raw);
            let mut entry = THREADENTRY32 {
                dwSize: size_of::<THREADENTRY32>() as u32,
                ..Default::default()
            };
            let mut ok = Thread32First(snapshot.as_raw_handle(), &mut entry);
            while ok != 0 {
                if entry.th32OwnerProcessID == self.pid {
                    self.visit(entry.th32ThreadID, policy, scan);
                }
                entry.dwSize = size_of::<THREADENTRY32>() as u32;
                ok = Thread32Next(snapshot.as_raw_handle(), &mut entry);
            }
        }
        Ok(())
    }

    fn visit(&self, tid: u32, policy: &Policy, scan: &mut Scan) {
        // SAFETY: all thread operations use one owned handle, never a recycled TID.
        unsafe {
            let raw = OpenThread(
                THREAD_QUERY_LIMITED_INFORMATION | THREAD_SET_LIMITED_INFORMATION,
                0,
                tid,
            );
            if raw.is_null() {
                return;
            }
            let thread = OwnedHandle::from_raw_handle(raw);
            let handle = thread.as_raw_handle();
            if GetProcessIdOfThread(handle) != self.pid
                || WaitForSingleObject(self.handle.as_raw_handle(), 0) != WAIT_TIMEOUT
            {
                return;
            }
            let mut text = ptr::null_mut();
            if (self.description)(handle, &mut text) < 0 || text.is_null() {
                return;
            }
            let mut len = 0;
            while len < 64 && *text.add(len) != 0 {
                len += 1;
            }
            let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast());
            let Some(role) = policy.role(&name) else {
                return;
            };
            let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
            if GetThreadTimes(handle, &mut created, &mut exit, &mut kernel, &mut user) == 0 {
                return;
            }
            let born = ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64;
            scan.visit(tid, born, role, || {
                if GetThreadPriority(handle) != THREAD_PRIORITY_NORMAL {
                    return Ok(false);
                }
                let priority = match role {
                    Role::Render | Role::Server => THREAD_PRIORITY_ABOVE_NORMAL,
                    _ => THREAD_PRIORITY_BELOW_NORMAL,
                };
                if SetThreadPriority(handle, priority) == 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(true)
                }
            });
        }
    }
}
