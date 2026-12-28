//! Keep the document and its drafts alive when the launcher is in the tray.
//! Native monitoring workers are independent of the WebView's script timers.
use tauri::{Manager, WebviewWindow};
use webview2_com::{
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Controller, ICoreWebView2_19, ICoreWebView2_3,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    },
    TrySuspendCompletedHandler,
};
use windows_core::Interface;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetAncestor, IsIconic, IsWindowVisible, GA_ROOT,
};

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Restore,
    LowMemory,
    Suspend,
}

fn action(requested: bool, current: bool, hidden: bool) -> Option<Action> {
    if requested != current {
        // A later visibility change overtook the queued WebView callback.
        None
    } else if current {
        Some(Action::Restore)
    } else if hidden {
        Some(Action::Suspend)
    } else {
        Some(Action::LowMemory)
    }
}

fn host_hidden(controller: &ICoreWebView2Controller) -> bool {
    // Wry may parent the controller to a child HWND. Check the actual host
    // here on the UI thread so a stale hide cannot blank a restored window.
    let mut parent = Default::default();
    unsafe {
        if controller.ParentWindow(&mut parent).is_err() {
            return false;
        }
        let host = GetAncestor(parent.0, GA_ROOT);
        !host.is_null() && IsWindowVisible(host) == 0 && IsIconic(host) == 0
    }
}

pub(super) fn update(window: &WebviewWindow, visible: bool) {
    let app = window.app_handle().clone();
    let _ = window.with_webview(move |view| {
        let controller = view.controller();
        let hidden = !visible && host_hidden(&controller);
        let Some(action) = action(visible, super::visible(&app), hidden) else {
            return;
        };
        // All COM calls, including the completion handler, run on WebView2's
        // owning thread. Memory targeting and suspension have separate APIs.
        unsafe {
            let core = controller.CoreWebView2().ok();
            let lifecycle = core.as_ref().and_then(|c| c.cast::<ICoreWebView2_3>().ok());
            if action == Action::Restore {
                if let Some(view) = &lifecycle {
                    let _ = view.Resume();
                }
                // Show even if Resume failed or the runtime declined suspension.
                let _ = controller.SetIsVisible(true);
            }
            if let Some(memory) = core.and_then(|c| c.cast::<ICoreWebView2_19>().ok()) {
                let level = if visible {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                } else {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                };
                let _ = memory.SetMemoryUsageTargetLevel(level);
            }
            let (Action::Suspend, Some(view)) = (action, lifecycle) else {
                return;
            };
            // TrySuspend requires an invisible controller. A minimized host
            // alone never causes us to hide the controller.
            if controller.SetIsVisible(false).is_err() {
                return;
            }
            let pending = view.clone();
            let handler = TrySuspendCompletedHandler::create(Box::new(move |status, suspended| {
                // Restore may have run while the suspension request was in flight.
                // A second hide takes precedence over an old completion.
                if status.is_ok() && suspended && super::visible(&app) {
                    let _ = pending.Resume();
                    let _ = controller.SetIsVisible(true);
                }
                Ok(())
            }));
            let _ = view.TrySuspend(&handler);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{action, Action};

    #[test]
    fn minimize_and_unknown_host_visibility_only_lower_the_memory_target() {
        assert_eq!(action(false, false, false), Some(Action::LowMemory));
        assert_eq!(action(false, false, true), Some(Action::Suspend));
    }

    #[test]
    fn rapid_restore_and_rehide_discard_stale_callbacks() {
        assert_eq!(action(false, true, true), None);
        assert_eq!(action(true, true, false), Some(Action::Restore));
        assert_eq!(action(true, true, true), Some(Action::Restore));
        assert_eq!(action(true, false, true), None);
        assert_eq!(action(false, false, true), Some(Action::Suspend));
    }
}
