//! Small hooks in the game's code, ported from Darner's `darner_loader::callhook` (GPL-3.0-or-later,
//! by TrustNo1 and Darner's contributors): a `call rel32` redirected to a thunk, or a function
//! entry turned into a jump to one. The thunk saves every volatile register, the flags and
//! xmm0-5, calls a routine of ours with a pointer to the saved general registers ([`Regs`]),
//! restores everything, runs the bytes it replaced and jumps on to the original code.
//!
//! The difference from Darner: Darner writes the game's code before any game thread runs; a
//! DLL comes in while the game runs. So every write here is made with all other threads of the
//! process suspended and none of them inside the bytes being changed ([`write_live`]).

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_CONTROL_AMD64, FlushInstructionCache, GetThreadContext,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_FREE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_READWRITE, VirtualAlloc, VirtualProtect,
    VirtualQuery,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread,
    SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};

/// The general registers as the thunk saved them, lowest address first; `ret` is the return
/// address on the stack.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Regs {
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rax: u64,
    pub flags: u64,
    pub ret: u64,
}

/// Called before the hooked code, with the saved registers.
pub type Before = unsafe extern "C" fn(*mut Regs);

/// Whether `code` (5 bytes at address `site`) is `call target`.
pub fn is_call_to(code: &[u8], site: usize, target: usize) -> bool {
    code.len() >= 5
        && code[0] == 0xE8
        && (site as i64 + 5 + i64::from(i32::from_le_bytes([code[1], code[2], code[3], code[4]]))) as usize == target
}

/// Decodes a 5-byte relative `call` (`0xE8`) or `jmp` (`0xE9`) target.
fn decode_rel32(code: &[u8], site: usize, opcode: u8) -> Option<usize> {
    if code.len() >= 5 && code[0] == opcode {
        let rel = i32::from_le_bytes([code[1], code[2], code[3], code[4]]);
        Some((site as i64 + 5 + i64::from(rel)) as usize)
    } else {
        None
    }
}

/// Decodes an indirect 14-byte `jmp qword ptr [rip+0]; <u64>` (`FF 25 00 00 00 00 <u64>`).
fn decode_jmp_abs(code: &[u8]) -> Option<usize> {
    if code.len() >= 14 && code[0..6] == [0xFF, 0x25, 0, 0, 0, 0] {
        Some(u64::from_le_bytes([
            code[6], code[7], code[8], code[9], code[10], code[11], code[12], code[13],
        ]) as usize)
    } else {
        None
    }
}

/// Whether the bytes at a function entry match the clean `prologue` OR an existing detour (`E9` or `FF 25`).
pub fn is_entry_or_hook(code: &[u8], prologue: &[u8]) -> bool {
    (code.len() >= prologue.len() && &code[..prologue.len()] == prologue)
        || (code.len() >= 5 && code[0] == 0xE9)
        || decode_jmp_abs(code).is_some()
}

/// Whether the 5 bytes at `site` are either `call target` OR a chained `call` detour (`0xE8`).
pub fn is_call_or_hook(code: &[u8], site: usize, target: usize) -> bool {
    is_call_to(code, site, target) || decode_rel32(code, site, 0xE8).is_some()
}

/// The thunk: saves, calls `before`, restores, runs `replaced`, jumps to `resume`.
fn before_thunk(before: usize, replaced: &[u8], resume: usize) -> Vec<u8> {
    let mut c = vec![0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53];
    c.extend([0x48, 0x81, 0xEC, 0x88, 0, 0, 0]); // sub rsp, 0x88
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x7F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu [rsp+..], xmmN
    }
    c.extend([0x48, 0x8D, 0x8C, 0x24, 0x88, 0, 0, 0]); // lea rcx, [rsp+0x88]: the saved registers
    c.extend([0x48, 0xB8]);
    c.extend((before as u64).to_le_bytes()); // mov rax, before
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x6F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu xmmN, [rsp+..]
    }
    c.extend([0x48, 0x81, 0xC4, 0x88, 0, 0, 0]); // add rsp, 0x88
    c.extend([0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58, 0x9D]);
    c.extend(replaced);
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    c.extend((resume as u64).to_le_bytes());
    c
}

/// A fresh 64 KiB allocation within rel32 reach of `near_to`, read-write.
fn alloc_near(near_to: usize) -> Result<*mut u8, String> {
    const GRANULE: usize = 0x1_0000;
    const REACH: usize = 0x7000_0000;
    let low = near_to.saturating_sub(REACH).max(0x1_0000);
    let high = near_to.saturating_add(REACH);
    // Downward from the target first, then upward.
    for upward in [false, true] {
        let mut at = (near_to & !(GRANULE - 1)).wrapping_sub(if upward { 0 } else { GRANULE });
        loop {
            if (!upward && at < low) || (upward && at > high) {
                break;
            }
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: a query of our own address space.
            if unsafe { VirtualQuery(at as *const c_void, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
                break;
            }
            if info.State == MEM_FREE {
                let start = (info.BaseAddress as usize + GRANULE - 1) & !(GRANULE - 1);
                let end = info.BaseAddress as usize + info.RegionSize;
                let try_at = if upward { start } else { (end - GRANULE) & !(GRANULE - 1) };
                if try_at >= start && try_at + GRANULE <= end {
                    // SAFETY: an allocation at a free address of our process.
                    let p = unsafe { VirtualAlloc(try_at as *const c_void, GRANULE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
                    if !p.is_null() {
                        return Ok(p.cast());
                    }
                }
            }
            at = if upward {
                info.BaseAddress as usize + info.RegionSize
            } else {
                let start = if info.State == MEM_FREE || info.AllocationBase.is_null() {
                    info.BaseAddress as usize
                } else {
                    info.AllocationBase as usize
                };
                if start < low + GRANULE {
                    break;
                }
                (start - GRANULE) & !(GRANULE - 1)
            };
        }
    }
    Err(format!("no free memory within reach of {near_to:#x}"))
}

/// Our code on a fresh page near `near_to`, made executable.
fn place(near_to: usize, code: &[u8]) -> Result<usize, String> {
    let page = alloc_near(near_to)?;
    // SAFETY: a fresh writable allocation of ours, 64 KiB.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len()) };
    let mut old = 0;
    // SAFETY: our page.
    if unsafe { VirtualProtect(page as _, 4096, PAGE_EXECUTE_READ, &mut old) } == 0 {
        return Err("VirtualProtect(thunk) failed".into());
    }
    Ok(page as usize)
}

fn rel32(from_end: usize, to: usize) -> Result<[u8; 4], String> {
    i32::try_from(to as i64 - from_end as i64).map(i32::to_le_bytes).map_err(|_| "thunk out of rel32 reach".to_string())
}

/// A change to the game's code: `new` over `expected` at `at`.
pub struct Patch {
    pub at: usize,
    pub expected: Vec<u8>,
    pub new: Vec<u8>,
    pub what: &'static str,
}

/// The patch that redirects the `call target` at `site` to a thunk running `before`.
/// Chains cleanly if another mod (such as `bbc_mods.dll`) already redirected the `call` (`0xE8`).
pub fn redirect_call(site: usize, target: usize, before: Before, skippable: bool, what: &'static str) -> Result<Patch, String> {
    let mut found = [0u8; 5];
    if !crate::mem::bytes(site, &mut found) {
        return Err(format!("{what}: cannot read bytes at {site:#x}"));
    }
    let next_target = if is_call_to(&found, site, target) {
        target
    } else if let Some(prev) = decode_rel32(&found, site, 0xE8) {
        crate::log(&format!("{what}: chaining onto existing call hook at {site:#x} -> {prev:#x}"));
        prev
    } else {
        return Err(format!("{what}: bytes at {site:#x} are {found:02x?}, not a call to {target:#x}"));
    };
    let mut code = before_thunk(before as usize, &[], next_target);
    if skippable {
        let at = code.len() - 14;
        code.splice(at..at, [0x48, 0x85, 0xC0, 0x74, 0x01, 0xC3]); // test rax, rax; jz +1; ret
    }
    let thunk = place(site, &code)?;
    let mut call = vec![0xE8];
    call.extend(rel32(site + 5, thunk)?);
    Ok(Patch { at: site, expected: found.to_vec(), new: call, what })
}

/// The patch that turns the entry `entry` into a jump to a thunk running `before`.
/// Accepts either the clean `prologue` OR an existing `E9` / `FF 25` detour placed by another mod
/// (chaining cleanly so both hooks run in sequence).
pub fn hook_entry(entry: usize, prologue: &[u8], before: Before, what: &'static str) -> Result<Patch, String> {
    let read_len = prologue.len().max(14);
    let mut found = vec![0u8; read_len];
    if !crate::mem::bytes(entry, &mut found) {
        return Err(format!("{what}: cannot read bytes at {entry:#x}"));
    }
    if &found[..prologue.len()] == prologue {
        let thunk = place(entry, &before_thunk(before as usize, prologue, entry + prologue.len()))?;
        let mut jump = vec![0xE9];
        jump.extend(rel32(entry + 5, thunk)?);
        jump.resize(prologue.len(), 0x90);
        return Ok(Patch { at: entry, expected: prologue.to_vec(), new: jump, what });
    }
    if let Some(prev) = decode_rel32(&found, entry, 0xE9) {
        crate::log(&format!("{what}: chaining onto existing E9 hook at {entry:#x} -> {prev:#x}"));
        let thunk = place(entry, &before_thunk(before as usize, &[], prev))?;
        let mut jump = vec![0xE9];
        jump.extend(rel32(entry + 5, thunk)?);
        return Ok(Patch { at: entry, expected: found[..5].to_vec(), new: jump, what });
    }
    if let Some(prev) = decode_jmp_abs(&found) {
        crate::log(&format!("{what}: chaining onto existing FF25 hook at {entry:#x} -> {prev:#x}"));
        let thunk = place(entry, &before_thunk(before as usize, &[], prev))?;
        let mut jump = vec![0xFF, 0x25, 0, 0, 0, 0];
        jump.extend((thunk as u64).to_le_bytes());
        return Ok(Patch { at: entry, expected: found[..14].to_vec(), new: jump, what });
    }
    Err(format!(
        "{what}: bytes at {entry:#x} are {:02x?}, expected {prologue:02x?} or detour",
        &found[..prologue.len()]
    ))
}

#[repr(C, align(16))]
struct AlignedContext(CONTEXT);

/// Writes every patch with all other threads of the process suspended, and only when none of
/// them stands inside the bytes being changed (else they are let go and it is tried again).
/// Nothing is allocated while threads are suspended (one of them may hold the heap's lock).
pub fn write_live(patches: &[Patch]) -> Result<(), String> {
    for attempt in 0..50 {
        let threads = other_threads();
        let mut suspended: Vec<HANDLE> = Vec::with_capacity(threads.len());
        let mut inside = false;
        for &h in &threads {
            // SAFETY: a handle of a thread of ours opened with the right to suspend it.
            if unsafe { SuspendThread(h) } != u32::MAX {
                suspended.push(h);
            }
        }
        for &h in &suspended {
            let mut ctx: AlignedContext = unsafe { std::mem::zeroed() };
            ctx.0.ContextFlags = CONTEXT_CONTROL_AMD64;
            // SAFETY: a suspended thread and a context of ours, aligned.
            if unsafe { GetThreadContext(h, &mut ctx.0) } != 0 {
                let rip = ctx.0.Rip as usize;
                if patches.iter().any(|p| rip > p.at && rip < p.at + p.new.len()) {
                    inside = true;
                    break;
                }
            }
        }
        let mut result = Ok(());
        if !inside {
            for p in patches {
                // SAFETY: the game's mapped code; all other threads are suspended.
                if let Err(e) = unsafe { write_code(p) } {
                    result = Err(e);
                    break;
                }
            }
        }
        for &h in &suspended {
            // SAFETY: as above.
            unsafe { ResumeThread(h) };
        }
        for h in threads {
            // SAFETY: our handle.
            unsafe { CloseHandle(h) };
        }
        if !inside {
            return result;
        }
        std::thread::sleep(std::time::Duration::from_millis(5 + attempt));
    }
    Err("a game thread stood inside the code to be changed every time".into())
}

/// Writes one patch if the bytes are still the expected ones. No allocation.
unsafe fn write_code(p: &Patch) -> Result<(), String> {
    let here = unsafe { std::slice::from_raw_parts(p.at as *const u8, p.expected.len()) };
    if here != p.expected.as_slice() {
        return Err(format!("{}: the bytes at {:#x} changed before they were written", p.what, p.at));
    }
    let mut old = 0;
    // SAFETY: the game's code range of this patch. Fall back to PAGE_EXECUTE_WRITECOPY for
    // runtime mappings under VODKA/Darner that reject PAGE_EXECUTE_READWRITE.
    let writable = unsafe {
        VirtualProtect(p.at as _, p.new.len(), PAGE_EXECUTE_READWRITE, &mut old) != 0
            || VirtualProtect(p.at as _, p.new.len(), PAGE_EXECUTE_WRITECOPY, &mut old) != 0
    };
    if !writable {
        return Err(format!("{}: VirtualProtect failed", p.what));
    }
    // SAFETY: writable now; every other thread is suspended and none is inside these bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(p.new.as_ptr(), p.at as *mut u8, p.new.len());
        VirtualProtect(p.at as _, p.new.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), p.at as _, p.new.len());
    }
    Ok(())
}

/// Handles of every other thread of this process, opened to suspend and read them.
fn other_threads() -> Vec<HANDLE> {
    let mut out = Vec::with_capacity(512);
    // SAFETY: a snapshot of the system's threads, filtered to ours.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let (pid, me) = (GetCurrentProcessId(), GetCurrentThreadId());
        let mut e: THREADENTRY32 = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        if Thread32First(snap, &mut e) != 0 {
            loop {
                if e.th32OwnerProcessID == pid && e.th32ThreadID != me {
                    let h = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, e.th32ThreadID);
                    if !h.is_null() {
                        out.push(h);
                    }
                }
                if Thread32Next(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaining_recognizes_clean_e9_ff25_and_e8() {
        let prologue = [0x48, 0x89, 0x5C, 0x24, 0x08, 0x57];
        assert!(is_entry_or_hook(&prologue, &prologue));
        let e9 = [0xE9, 0x10, 0x00, 0x00, 0x00, 0x90];
        assert!(is_entry_or_hook(&e9, &prologue));
        assert_eq!(decode_rel32(&e9, 0x1000, 0xE9), Some(0x1015));

        let mut ff25 = [0u8; 14];
        ff25[..6].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
        ff25[6..14].copy_from_slice(&0x7FF7_1234_5678u64.to_le_bytes());
        assert!(is_entry_or_hook(&ff25, &prologue));
        assert_eq!(decode_jmp_abs(&ff25), Some(0x7FF7_1234_5678));

        let e8 = [0xE8, 0xFB, 0xFF, 0xFF, 0xFF]; // call site+0
        assert!(is_call_or_hook(&e8, 0x2000, 0x3000));
        assert_eq!(decode_rel32(&e8, 0x2000, 0xE8), Some(0x2000));
    }

    #[test]
    fn roster_contains_all_known_characters_for_both_leads() {
        let lucia = crate::settings::roster(0);
        let jason = crate::settings::roster(1);
        assert_eq!(crate::roster::ALL.len(), 313);
        assert_eq!(lucia.len(), 315); // Lucia + 313 story chars + Jason
        assert_eq!(jason.len(), 315); // Jason + 313 story chars + Lucia
        assert_eq!(lucia[0].key, 0);
        assert_eq!(jason[0].key, 0);
        assert_eq!(crate::roster::ALL.iter().filter(|c| c.3 == b'f').count(), 85);
        assert_eq!(crate::roster::ALL.iter().filter(|c| c.3 == b'm').count(), 228);
        assert_eq!(crate::roster::ALL.iter().filter(|c| c.3 == b'?').count(), 0);
        assert!(crate::roster::ALL.iter().all(|c| c.4 >= 1));
        assert!(crate::roster::ALL.iter().any(|c| c.0 == "andy" && c.3 == b'f' && c.4 == 10));
        assert!(crate::roster::ALL.iter().any(|c| c.0 == "samantha" && c.3 == b'f'));
        assert!(lucia.iter().any(|c| c.id == "mandy"));
        assert!(lucia.iter().any(|c| c.id == "vicki"));
        assert!(lucia.iter().any(|c| c.id == "baelux"));
        assert!(jason.iter().any(|c| c.id == "raul"));
    }
}
