use windows::Win32::Foundation::{CloseHandle, HANDLE};
pub struct Handle(pub HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
pub fn text(value: &[u16]) -> String {
    String::from_utf16_lossy(&value[..value.iter().position(|&v| v == 0).unwrap_or(value.len())])
}
pub fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
pub fn error(operation: &str, code: u32) -> String {
    format!(
        "{operation}：{} ({code})",
        windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(code)).message()
    )
}

pub(super) fn apply_memory_list_command(command: u32) -> i32 {
    // Class 80 (SystemMemoryListInformation) receives one SYSTEM_MEMORY_LIST_COMMAND.
    #[link(name = "ntdll")]
    extern "system" {
        fn NtSetSystemInformation(class: i32, information: *const u32, length: u32) -> i32;
    }
    unsafe { NtSetSystemInformation(80, &command, std::mem::size_of::<u32>() as u32) }
}
