//! The web view's script answers, without WebKit: a reply is read as text only when it is a string. Every page script
//! answers with one; anything else (a number, an object) is read as no answer, as a failed eval is, never as a crash.
#![cfg(target_os = "macos")]
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSNumber, NSString};
use peek::mac::webview::reply_text;

#[test]
fn a_reply_that_is_not_a_string_is_no_answer() {
    let text = NSString::from_str("[2,0,300]");
    let any: &AnyObject = &text;
    assert_eq!(reply_text(Some(any)), Some("[2,0,300]".to_string()));
    let number = NSNumber::new_i32(0);
    let any: &AnyObject = &number;
    assert_eq!(reply_text(Some(any)), None);
    let array = NSArray::<NSString>::new();
    let any: &AnyObject = &array;
    assert_eq!(reply_text(Some(any)), None);
    assert_eq!(reply_text(None), None);
}
