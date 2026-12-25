//! Where the game is: Pengvin says so.
use windows_sys::Win32::Foundation::HMODULE;

pub(crate) fn game() -> Option<(HMODULE, u64)> {
    let h = super::host().filter(|h| h.title_timestamp == crate::game::BUILD && h.title_base != 0)?;
    // The one build this is for has one size, whether what Pengvin says is that of the file or of the pages.
    (h.title_image_size.next_multiple_of(0x1000) >= crate::world::SIZE - 0x1000).then_some((h.title_base as HMODULE, crate::world::SIZE.into()))
}
