//! Visual preferences: reading through system APIs (`NSUserDefaults`,
//! `NSColor`, `NSWorkspace`) and change notification through notifications. Values that
//! the system does not expose become `None` (unknown), never "false".

use crate::MacPlatform;
use iron_platform::{
    NativeWindowHandle, PlatformResult, PreferencesSubscription, SystemPreferences,
    SystemPreferencesProvider, WakeFn,
};

impl SystemPreferencesProvider for MacPlatform {
    fn read(&self) -> PlatformResult<SystemPreferences> {
        #[cfg(target_os = "macos")]
        {
            Ok(crate::native::prefs::read())
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(iron_platform::PlatformError::unsupported(
                "system preferences",
                "macos",
            ))
        }
    }

    fn subscribe(
        &self,
        _window: NativeWindowHandle,
        wake: WakeFn,
    ) -> PlatformResult<Box<dyn PreferencesSubscription>> {
        #[cfg(target_os = "macos")]
        {
            Ok(Box::new(crate::native::prefs::subscribe(wake)))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = wake;
            Err(iron_platform::PlatformError::unsupported(
                "preferences change notification",
                "macos",
            ))
        }
    }
}
