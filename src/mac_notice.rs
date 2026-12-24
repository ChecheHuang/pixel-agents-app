//! macOS 的系統通知，點了會回呼（notify.rs 用）。
//!
//! 直接用 NSUserNotificationCenter：notify-rust 要收點擊得卡住一條執行緒等主迴圈，不可靠；自己掛 delegate 的話，
//! 點擊由 app 本來就在跑的主迴圈送來。這組 API 已標為棄用但仍可用；新的 UserNotifications 要先跟使用者要權限，
//! 而且對沒有開發者憑證的 app 不穩定。

// 整個檔案都在用棄用的 NSUserNotification（原因見上）
#![allow(deprecated)]

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{
    NSObject, NSObjectProtocol, NSString, NSUserNotification, NSUserNotificationCenter, NSUserNotificationCenterDelegate,
};

type OnClick = Box<dyn Fn(u32)>;

pub struct ClickHandler {
    on_click: OnClick,
}

define_class!(
    // SAFETY：NSObject 可以繼承；沒有實作 Drop。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaNoticeDelegate"]
    #[ivars = ClickHandler]
    struct NoticeDelegate;

    unsafe impl NSObjectProtocol for NoticeDelegate {}

    unsafe impl NSUserNotificationCenterDelegate for NoticeDelegate {
        #[unsafe(method(userNotificationCenter:didActivateNotification:))]
        fn did_activate(&self, center: &NSUserNotificationCenter, notification: &NSUserNotification) {
            let target = notification.identifier().and_then(|identifier| target_of(&identifier.to_string()));
            if let Some(target) = target {
                (self.ivars().on_click)(target);
            }
            center.removeDeliveredNotification(notification);
        }

        // app 在前景時系統預設不顯示；該不該通知前端已經判斷過了
        #[unsafe(method(userNotificationCenter:shouldPresentNotification:))]
        fn should_present(&self, _center: &NSUserNotificationCenter, _notification: &NSUserNotification) -> bool {
            true
        }
    }
);

/// 通知的識別碼帶著要打開的 agent；後面加流水號，同一個 agent 的下一則才會再跳出來，而不是默默換掉上一則。
fn identifier_of(target: u32, serial: u128) -> String {
    format!("{target}:{serial}")
}

fn target_of(identifier: &str) -> Option<u32> {
    identifier.split_once(':')?.0.parse().ok()
}

fn notification_center() -> Option<Retained<NSUserNotificationCenter>> {
    // 不是從 .app 開的（開發版）拿到的是 nil，產生的綁定遇到 nil 會 panic，所以自己呼叫
    // SAFETY：這個類別方法沒有參數，回傳物件或 nil。
    unsafe { msg_send![NSUserNotificationCenter::class(), defaultUserNotificationCenter] }
}

pub struct MacNotice {
    pub target: u32,
    pub title: String,
    pub body: String,
}

/// 在主執行緒呼叫。`on_click` 只在第一次用到：之後每則通知都由同一個 delegate 處理，靠識別碼分辨要打開誰。
pub fn show(notice: &MacNotice, on_click: impl Fn(u32) + 'static) -> Result<(), String> {
    thread_local! {
        // delegate 是弱參考，要自己留著
        static DELEGATE: OnceCell<Retained<NoticeDelegate>> = const { OnceCell::new() };
    }
    let main = MainThreadMarker::new().ok_or("通知要在主執行緒送出")?;
    let center = notification_center().ok_or("要從「工坊.app」開啟才能用系統通知")?;
    DELEGATE.with(|slot| {
        let delegate = slot.get_or_init(|| {
            let handler = NoticeDelegate::alloc(main).set_ivars(ClickHandler { on_click: Box::new(on_click) });
            // SAFETY：NSObject 的 init，簽章正確。
            unsafe { msg_send![super(handler), init] }
        });
        // SAFETY：delegate 留在 DELEGATE 裡，活得跟主執行緒一樣久。
        unsafe { center.setDelegate(Some(ProtocolObject::from_ref(&**delegate))) };
    });
    let serial = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis());
    let notification = NSUserNotification::new();
    notification.setIdentifier(Some(&NSString::from_str(&identifier_of(notice.target, serial))));
    notification.setTitle(Some(&NSString::from_str(&notice.title)));
    notification.setInformativeText(Some(&NSString::from_str(&notice.body)));
    center.deliverNotification(&notification);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identifier_carries_the_target() {
        assert_eq!(target_of(&identifier_of(7, 1_765_000_000_123)), Some(7));
        assert_eq!(target_of(&identifier_of(u32::MAX, 1)), Some(u32::MAX));
        assert_eq!(target_of("別的通知"), None);
    }
}
