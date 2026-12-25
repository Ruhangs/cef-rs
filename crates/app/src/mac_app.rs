//! macOS 必需的 `NSApplication` 子类，遵循 `CefAppProtocol` (`CrAppProtocol` / `CrAppControlProtocol`)。
//! 若缺少该子类，CEF 在 macOS 上处理右键菜单与 AppKit 事件时会触发 `isHandlingSendEvent` 崩溃。

#![cfg(target_os = "macos")]

use cef::application_mac::{CefAppProtocol, CrAppControlProtocol, CrAppProtocol};
use objc2::runtime::{Bool, NSObjectProtocol};
use objc2::{define_class, msg_send, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSEvent};
use std::cell::Cell;

#[derive(Default)]
pub struct AppIvars {
    handling_send_event: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSApplication))]
    #[thread_kind = MainThreadOnly]
    #[ivars = AppIvars]
    pub struct WebMcpApplication;

    unsafe impl NSObjectProtocol for WebMcpApplication {}

    unsafe impl CrAppProtocol for WebMcpApplication {
        #[unsafe(method(isHandlingSendEvent))]
        unsafe fn is_handling_send_event(&self) -> Bool {
            Bool::new(self.ivars().handling_send_event.get())
        }
    }

    unsafe impl CrAppControlProtocol for WebMcpApplication {
        #[unsafe(method(setHandlingSendEvent:))]
        unsafe fn set_handling_send_event(&self, handling_send_event: Bool) {
            self.ivars()
                .handling_send_event
                .set(handling_send_event.as_bool());
        }
    }

    unsafe impl CefAppProtocol for WebMcpApplication {}

    impl WebMcpApplication {
        #[unsafe(method(sendEvent:))]
        unsafe fn send_event(&self, event: &NSEvent) {
            let was_handling = self.ivars().handling_send_event.get();
            self.ivars().handling_send_event.set(true);
            let _: () = unsafe { msg_send![super(self), sendEvent: event] };
            self.ivars().handling_send_event.set(was_handling);
        }
    }
);

/// 必须在 `cef::initialize` 之前在主线程调用，将共享 NSApplication 实例绑定为 `WebMcpApplication`。
pub fn register_mac_application() {
    let mtm = MainThreadMarker::new().expect("register_mac_application must run on main thread");
    let _app: objc2::rc::Retained<WebMcpApplication> =
        unsafe { msg_send![WebMcpApplication::class(), sharedApplication] };
    let _ = mtm;
}
