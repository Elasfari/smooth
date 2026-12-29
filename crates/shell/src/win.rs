#[cfg(not(windows))]
#[path = "win_linux.rs"]
mod backend;
#[cfg(windows)]
#[path = "win32.rs"]
mod win32;

#[cfg(windows)]
pub mod vk {
    pub use windows::Win32::UI::Input::KeyboardAndMouse::*;
    pub fn vk_to_char(k: VIRTUAL_KEY) -> Option<char> {
        unsafe { char::from_u32(MapVirtualKeyW(k.0 as u32, MAPVK_VK_TO_CHAR) & 0xffff) }
    }
}

#[cfg(not(windows))]
pub use backend::*;
#[cfg(windows)]
pub use vk::vk_to_char;
#[cfg(windows)]
pub use win32::*;
