//! The modifier keys held right now, from the system: a drag from another
//! app (Finder) sends the window no key events, so the last ones it saw
//! may be stale when the files are dropped.

use dreist_gui::app::Mods;

/// Update Shift and Alt (Option) in `mods` from the system where it can
/// tell (macOS); unit tests keep `mods` as they set them.
pub fn refresh(mods: &mut Mods) {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventSourceFlagsState(state: i32) -> u64;
        }
        // kCGEventSourceStateCombinedSessionState; kCGEventFlagMaskShift,
        // kCGEventFlagMaskAlternate.
        // SAFETY: a plain query of the current keyboard state.
        let flags = unsafe { CGEventSourceFlagsState(0) };
        mods.shift = flags & 0x0002_0000 != 0;
        mods.alt = flags & 0x0008_0000 != 0;
    }
    let _ = mods;
}
